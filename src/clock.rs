//! Fecha y hora del equipo, con los formatos de la configuración (los de `SimpleDateFormat` de Java).

use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows_sys::Win32::System::SystemInformation::{GetLocalTime, GetSystemTime};
use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Moment {
    pub year: u16,
    pub month: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
}

impl From<SYSTEMTIME> for Moment {
    fn from(t: SYSTEMTIME) -> Self {
        Self { year: t.wYear, month: t.wMonth, day: t.wDay, hour: t.wHour, minute: t.wMinute, second: t.wSecond }
    }
}

impl Moment {
    pub fn now() -> Self {
        let mut t = SYSTEMTIME::default();
        // SAFETY: estructura local.
        unsafe { GetLocalTime(&mut t) };
        t.into()
    }

    pub fn utc() -> Self {
        let mut t = SYSTEMTIME::default();
        // SAFETY: estructura local.
        unsafe { GetSystemTime(&mut t) };
        t.into()
    }

    /// Hora local de una fecha de Windows.
    pub fn from_file_time(time: &FILETIME) -> Option<Self> {
        let (mut utc, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
        // SAFETY: estructuras locales; con zona nula se usa la del equipo.
        let ok = unsafe {
            FileTimeToSystemTime(time, &mut utc) != 0
                && SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local) != 0
        };
        ok.then(|| local.into())
    }

    /// `28/12/2026 14:05:09`.
    pub fn text(&self) -> String {
        self.format("dd/MM/yyyy HH:mm:ss")
    }

    /// Aplica un formato de Java como `dd-MM-yyyy HH:mm:ss -05:00`.
    pub fn format(&self, pattern: &str) -> String {
        let chars: Vec<char> = pattern.chars().collect();
        let (mut out, mut i, mut quoted) = (String::new(), 0, false);
        while i < chars.len() {
            let c = chars[i];
            let run = chars[i..].iter().take_while(|&&x| x == c).count();
            if c == '\'' {
                quoted = !quoted;
                i += 1;
                continue;
            }
            let twelve = if self.hour.is_multiple_of(12) { 12 } else { self.hour % 12 };
            let value = match c {
                _ if quoted => None,
                'd' => Some(self.day),
                'M' => Some(self.month),
                'y' if run == 2 => Some(self.year % 100),
                'y' => Some(self.year),
                'H' => Some(self.hour),
                'h' => Some(twelve),
                'm' => Some(self.minute),
                's' => Some(self.second),
                _ => None,
            };
            match value {
                Some(v) => out.push_str(&format!("{v:0run$}")),
                None if c == 'a' && !quoted => out.push_str(if self.hour < 12 { "AM" } else { "PM" }),
                None => out.extend(std::iter::repeat_n(c, run)),
            }
            i += run;
        }
        out
    }
}

/// Fecha con su huso, como la guardan los PDF: `D:20261228140500-05'00'`.
pub fn pdf_date() -> String {
    let (t, utc) = (Moment::now(), Moment::utc());
    let minutes = |t: &Moment| i32::from(t.hour) * 60 + i32::from(t.minute);
    let day = |t: &Moment| (t.year, t.month, t.day);
    let days = i32::from(day(&t) > day(&utc)) - i32::from(day(&t) < day(&utc));
    // Entre las dos consultas puede cambiar el minuto: los husos van de cuarto en cuarto de hora.
    let offset = (f64::from(minutes(&t) - minutes(&utc) + days * 1440) / 15.0).round() as i32 * 15;
    let sign = if offset < 0 { '-' } else { '+' };
    format!("D:{}{sign}{:02}'{:02}'", t.format("yyyyMMddHHmmss"), offset.abs() / 60, offset.abs() % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_like_java() {
        let t = Moment { year: 2026, month: 3, day: 7, hour: 14, minute: 5, second: 9 };
        assert_eq!(t.format("dd-MM-yyyy HH:mm:ss -05:00"), "07-03-2026 14:05:09 -05:00");
        assert_eq!(t.format("d/M/yy hh:mm a 'de' yyyy"), "7/3/26 02:05 PM de 2026");
    }
}
