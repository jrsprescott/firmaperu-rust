//! Mensaje criptográfico de la firma (PKCS#7) y su sello de tiempo (RFC 3161).

use std::ffi::c_void;
use std::ptr;

use windows_sys::Win32::Foundation::{ERROR_CANCELLED, GetLastError};
use windows_sys::Win32::Security::Cryptography::{
    BCRYPT_SHA256_ALG_HANDLE, BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptCreateHash, BCryptDestroyHash, BCryptFinishHash,
    BCryptGenRandom, BCryptHashData, CERT_CONTEXT, CMSG_CTRL_ADD_SIGNER_UNAUTH_ATTR,
    CMSG_CTRL_ADD_SIGNER_UNAUTH_ATTR_PARA, CMSG_ENCODED_MESSAGE, CMSG_ENCRYPTED_DIGEST, CMSG_SIGNER_UNAUTH_ATTR_PARAM,
    CRYPT_ACQUIRE_ALLOW_NCRYPT_KEY_FLAG, CRYPT_ACQUIRE_CACHE_FLAG, CRYPT_ACQUIRE_WINDOW_HANDLE_FLAG, CRYPT_ATTRIBUTE,
    CRYPT_ATTRIBUTES, CRYPT_INTEGER_BLOB, CRYPT_SIGN_MESSAGE_PARA, CRYPT_TIMESTAMP_CONTEXT, CertCloseStore,
    CertFreeCertificateContext, CryptAcquireCertificatePrivateKey, CryptMemFree, CryptMsgClose, CryptMsgControl,
    CryptMsgGetParam, CryptMsgOpenToDecode, CryptMsgUpdate, CryptSignMessage, CryptVerifyTimeStampSignature,
};

use crate::cert::{Certificate, ENCODING};
use crate::clock::Moment;
use crate::config::Tsa;
use crate::http;
use crate::sign::SignError;

/// Huella SHA-256 de varios trozos seguidos.
pub fn sha256(parts: &[&[u8]]) -> Result<[u8; 32], String> {
    let mut hash = ptr::null_mut();
    let mut out = [0u8; 32];
    // SAFETY: algoritmo predefinido de Windows 10; con objeto nulo Windows reserva la memoria, que se libera una vez, y
    // cada trozo se lee con su tamaño real.
    let ok = unsafe {
        if BCryptCreateHash(BCRYPT_SHA256_ALG_HANDLE, &mut hash, ptr::null_mut(), 0, ptr::null(), 0, 0) < 0 {
            return Err("Windows no pudo calcular la huella.".into());
        }
        let ok = parts
            .iter()
            .flat_map(|p| p.chunks(1 << 30))
            .all(|p| BCryptHashData(hash, p.as_ptr(), p.len() as u32, 0) >= 0)
            && BCryptFinishHash(hash, out.as_mut_ptr(), 32, 0) >= 0;
        BCryptDestroyHash(hash);
        ok
    };
    if ok { Ok(out) } else { Err("Windows no pudo calcular la huella.".into()) }
}

/// Elemento DER con su etiqueta y longitud.
fn der(tag: u8, content: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    let len = content.len();
    if len < 128 {
        out.push(len as u8);
    } else {
        let bytes: Vec<u8> = len.to_be_bytes().into_iter().skip_while(|&b| b == 0).collect();
        out.push(0x80 | bytes.len() as u8);
        out.extend(bytes);
    }
    out.extend(content);
    out
}

/// Lee un elemento DER: etiqueta, contenido y lo que sigue.
fn read_der(data: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&tag, rest) = data.split_first()?;
    let (&first, rest) = rest.split_first()?;
    let (len, rest) = if first < 128 {
        (usize::from(first), rest)
    } else {
        let count = usize::from(first & 127);
        if !(1..=4).contains(&count) {
            return None;
        }
        let (bytes, rest) = rest.split_at_checked(count)?;
        (bytes.iter().fold(0, |n, &b| n << 8 | usize::from(b)), rest)
    };
    let (content, rest) = rest.split_at_checked(len)?;
    Some((tag, content, rest))
}

/// Pide a Windows que firme los trozos. Es cuando se escribe el PIN, sobre la ventana `owner`.
///
/// # Errors
///
/// Si se cancela el PIN o la clave no responde.
pub fn sign(cert: &Certificate, owner: isize, parts: &[&[u8]], room: usize) -> Result<Vec<u8>, SignError> {
    // Identifica el certificado dentro de lo firmado, para que no se pueda cambiar por otro (RFC 5035).
    let mut id = der(0x30, &der(0x30, &der(0x30, &der(0x04, &sha256(&[cert.encoded()])?))));
    let mut id = CRYPT_INTEGER_BLOB { cbData: id.len() as u32, pbData: id.as_mut_ptr() };
    let mut time = der(0x17, format!("{}Z", Moment::utc().format("yyMMddHHmmss")).as_bytes());
    let mut time = CRYPT_INTEGER_BLOB { cbData: time.len() as u32, pbData: time.as_mut_ptr() };
    let (mut id_oid, mut time_oid) = (*b"1.2.840.113549.1.9.16.2.47\0", *b"1.2.840.113549.1.9.5\0");
    let mut attributes = [
        CRYPT_ATTRIBUTE { pszObjId: id_oid.as_mut_ptr(), cValue: 1, rgValue: &mut id },
        CRYPT_ATTRIBUTE { pszObjId: time_oid.as_mut_ptr(), cValue: 1, rgValue: &mut time },
    ];
    let mut algorithm = *b"2.16.840.1.101.3.4.2.1\0";
    let issuers = cert.issuers();
    let mut included: Vec<*mut CERT_CONTEXT> =
        std::iter::once(cert).chain(&issuers).map(|c| c.as_ptr().cast_mut()).collect();
    let mut para = CRYPT_SIGN_MESSAGE_PARA {
        cbSize: size_of::<CRYPT_SIGN_MESSAGE_PARA>() as u32,
        dwMsgEncodingType: ENCODING,
        pSigningCert: cert.as_ptr(),
        cMsgCert: included.len() as u32,
        rgpMsgCert: included.as_mut_ptr(),
        cAuthAttr: attributes.len() as u32,
        rgAuthAttr: attributes.as_mut_ptr(),
        ..Default::default()
    };
    para.HashAlgorithm.pszObjId = algorithm.as_mut_ptr();
    let pointers: Vec<*const u8> = parts.iter().map(|p| p.as_ptr()).collect();
    let lengths: Vec<u32> = parts
        .iter()
        .map(|p| u32::try_from(p.len()))
        .collect::<Result<_, _>>()
        .map_err(|_| "El documento es demasiado grande para firmarlo.")?;
    let mut out = vec![0u8; room * 2];
    let mut len = out.len() as u32;
    // SAFETY: todas las estructuras y los trozos viven hasta el final de la llamada, y el búfer declara su tamaño real.
    // La clave queda guardada en el propio certificado, así que en un lote se abre una sola vez.
    let ok = unsafe {
        let owner = owner as *mut c_void;
        let (mut key, mut spec, mut must_free) = (0, 0, 0);
        let flags = CRYPT_ACQUIRE_CACHE_FLAG
            | CRYPT_ACQUIRE_ALLOW_NCRYPT_KEY_FLAG
            | if owner.is_null() { 0 } else { CRYPT_ACQUIRE_WINDOW_HANDLE_FLAG };
        let window = if owner.is_null() { ptr::null() } else { (&raw const owner).cast() };
        CryptAcquireCertificatePrivateKey(cert.as_ptr(), flags, window, &mut key, &mut spec, &mut must_free) != 0
            && CryptSignMessage(
                &para,
                1,
                parts.len() as u32,
                pointers.as_ptr(),
                lengths.as_ptr(),
                out.as_mut_ptr(),
                &mut len,
            ) != 0
    };
    if !ok {
        // SAFETY: lee el error del hilo.
        return Err(SignError::Key(explained(unsafe { GetLastError() })));
    }
    out.truncate(len as usize);
    Ok(out)
}

fn explained(code: u32) -> String {
    /// `ERROR_CANCELLED` como resultado de COM.
    const CANCELLED: u32 = 0x8007_0000 | ERROR_CANCELLED;
    match code {
        ERROR_CANCELLED | CANCELLED | 0x8009_0036 | 0x8010_006E | 0x8010_0002 => "Se canceló el PIN.".into(),
        0x8010_006B => "El PIN no es correcto. Cuidado: tras varios intentos se bloquea.".into(),
        0x8010_006C => "El PIN está bloqueado. Debe desbloquearlo la entidad que emitió el certificado.".into(),
        0x8010_0068 | 0x8010_0069 | 0x8010_000C | 0x8010_0017 | 0x8010_002E => {
            "No se encontró la tarjeta. Revisa el lector y que el DNI esté bien insertado, y vuelve a firmar.".into()
        }
        0x8009_000D | 0x8009_0016 | 0x8009_200B => {
            "Este certificado no tiene su clave privada disponible en este equipo.".into()
        }
        0x8009_0008 => "El programa de este certificado no admite SHA-256; actualízalo para poder firmar.".into(),
        _ => format!("Windows no pudo firmar (código {code:#010X})."),
    }
}

/// Mensaje abierto por Windows.
struct Message(*mut c_void);

impl Drop for Message {
    fn drop(&mut self) {
        // SAFETY: mensaje propio, que se cierra una vez.
        unsafe { CryptMsgClose(self.0) };
    }
}

impl Message {
    fn open(data: &[u8]) -> Option<Self> {
        // SAFETY: los datos se leen con su tamaño real; el mensaje se cierra al salir.
        unsafe {
            let message = CryptMsgOpenToDecode(ENCODING, 0, 0, 0, ptr::null(), ptr::null());
            if message.is_null() {
                return None;
            }
            let message = Self(message);
            (CryptMsgUpdate(message.0, data.as_ptr(), u32::try_from(data.len()).ok()?, 1) != 0).then_some(message)
        }
    }

    /// Dato del mensaje, alineado para las estructuras de Windows.
    fn param(&self, kind: u32) -> Option<(Vec<u64>, usize)> {
        let mut len = 0;
        // SAFETY: la primera llamada informa el tamaño y la segunda recibe un búfer que lo cubre.
        unsafe {
            if CryptMsgGetParam(self.0, kind, 0, ptr::null_mut(), &mut len) == 0 {
                return None;
            }
            let mut out = vec![0u64; (len as usize).div_ceil(8)];
            (CryptMsgGetParam(self.0, kind, 0, out.as_mut_ptr().cast(), &mut len) != 0).then_some((out, len as usize))
        }
    }

    fn bytes(&self, kind: u32) -> Option<Vec<u8>> {
        let (data, len) = self.param(kind)?;
        Some(data.iter().flat_map(|n| n.to_ne_bytes()).take(len).collect())
    }
}

/// Comprueba un sello sobre `data`. Devuelve la hora que certifica y el número al azar que contestó.
fn check_token(token: &[u8], data: &[u8]) -> Option<(Moment, Vec<u8>)> {
    let mut context: *mut CRYPT_TIMESTAMP_CONTEXT = ptr::null_mut();
    let (mut signer, mut store) = (ptr::null_mut(), ptr::null_mut());
    // SAFETY: datos vivos con su tamaño real; lo que Windows devuelve se libera una vez.
    unsafe {
        let ok = CryptVerifyTimeStampSignature(
            token.as_ptr(),
            u32::try_from(token.len()).ok()?,
            data.as_ptr(),
            u32::try_from(data.len()).ok()?,
            ptr::null_mut(),
            &mut context,
            &mut signer,
            &mut store,
        ) != 0;
        let info = context.as_ref().filter(|_| ok).and_then(|c| c.pTimeStamp.as_ref());
        let result = info.and_then(|i| {
            let nonce = match i.Nonce.cbData {
                0 => Vec::new(),
                n => std::slice::from_raw_parts(i.Nonce.pbData, n as usize).to_vec(),
            };
            Some((Moment::from_file_time(&i.ftTime)?, nonce))
        });
        if !context.is_null() {
            CryptMemFree(context.cast());
        }
        if !signer.is_null() {
            CertFreeCertificateContext(signer);
        }
        if !store.is_null() {
            CertCloseStore(store, 0);
        }
        result
    }
}

fn base64(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for part in data.chunks(3) {
        let n = part.iter().fold(0u32, |n, &b| n << 8 | u32::from(b)) << (8 * (3 - part.len()));
        for i in 0..4 {
            let letter = char::from(TABLE[(n >> (18 - 6 * i) & 63) as usize]);
            out.push(if i <= part.len() { letter } else { '=' });
        }
    }
    out
}

/// Añade un sello de tiempo a un mensaje firmado. Al servicio solo se le envía una huella, nunca el documento.
///
/// # Errors
///
/// Si el servicio no responde o su sello no corresponde a esta firma.
pub fn stamp_time(signed: &[u8], tsa: &Tsa) -> Result<Vec<u8>, String> {
    const MAX: usize = 1 << 20;
    const BAD: &str = "El servicio de sellos de tiempo dio una respuesta que no es válida.";
    if !matches!(tsa.algorithm.as_str(), "" | "SHA-256") {
        return Err("El servicio de sellos de tiempo debe usar SHA-256.".into());
    }
    let message = Message::open(signed).ok_or("La firma no se pudo leer.")?;
    let signature = message.bytes(CMSG_ENCRYPTED_DIGEST).ok_or("La firma no se pudo leer.")?;
    let mut nonce = [0u8; 8];
    // SAFETY: búfer local con su tamaño real.
    if unsafe { BCryptGenRandom(ptr::null_mut(), nonce.as_mut_ptr(), 8, BCRYPT_USE_SYSTEM_PREFERRED_RNG) } < 0 {
        return Err("Windows no pudo generar un número al azar.".into());
    }
    // Positivo y sin ceros al principio.
    nonce[0] = nonce[0] & 0x7F | 0x40;
    let sha = [0x30, 13, 6, 9, 0x60, 0x86, 0x48, 1, 0x65, 3, 4, 2, 1, 5, 0];
    let imprint = der(0x30, &[&sha[..], &der(4, &sha256(&[&signature])?)].concat());
    let query = der(0x30, &[&[2, 1, 1][..], &imprint, &der(2, &nonce), &[1, 1, 0xFF]].concat());
    let mut headers = String::from("Content-Type: application/timestamp-query\r\n");
    if !tsa.user.is_empty() {
        let login = base64(format!("{}:{}", tsa.user, tsa.password).as_bytes());
        headers.push_str(&format!("Authorization: Basic {login}\r\n"));
    }
    let answer = http::request(&tsa.url, &headers, Some(&query), MAX)?;
    let token = read_der(&answer).filter(|a| a.0 == 0x30).and_then(|(_, body, _)| {
        let (_, status, token) = read_der(body)?;
        let (_, code, _) = read_der(status)?;
        (matches!(code, [0 | 1]) && !token.is_empty()).then_some(token)
    });
    let token = token.ok_or("El servicio de sellos de tiempo rechazó la petición.")?;
    let (_, mut answered) = check_token(token, &signature).ok_or(BAD)?;
    answered.reverse();
    if answered.strip_prefix(&[0]).unwrap_or(&answered) != nonce {
        return Err(BAD.into());
    }
    let oid = [6, 11, 0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 1, 9, 16, 2, 14];
    let mut attribute = der(0x30, &[&oid[..], &der(0x31, token)].concat());
    let para = CMSG_CTRL_ADD_SIGNER_UNAUTH_ATTR_PARA {
        cbSize: size_of::<CMSG_CTRL_ADD_SIGNER_UNAUTH_ATTR_PARA>() as u32,
        dwSignerIndex: 0,
        blob: CRYPT_INTEGER_BLOB { cbData: attribute.len() as u32, pbData: attribute.as_mut_ptr() },
    };
    // SAFETY: mensaje abierto y atributo vivo durante la llamada.
    let ok = unsafe { CryptMsgControl(message.0, 0, CMSG_CTRL_ADD_SIGNER_UNAUTH_ATTR, (&raw const para).cast()) } != 0;
    ok.then(|| message.bytes(CMSG_ENCODED_MESSAGE)).flatten().ok_or("No se pudo añadir el sello de tiempo.".into())
}

/// Hora certificada por un servicio de sellos, si la firma lleva uno válido.
pub fn stamped_time(signed: &[u8]) -> Option<Moment> {
    const OID: &[u8] = b"1.2.840.113549.1.9.16.2.14";
    let message = Message::open(signed)?;
    let signature = message.bytes(CMSG_ENCRYPTED_DIGEST)?;
    let (data, _) = message.param(CMSG_SIGNER_UNAUTH_ATTR_PARAM)?;
    // SAFETY: Windows llenó el búfer, alineado, con esta estructura; sus punteros apuntan dentro de él.
    let token = unsafe {
        let list = &*data.as_ptr().cast::<CRYPT_ATTRIBUTES>();
        std::slice::from_raw_parts(list.rgAttr, list.cAttr as usize)
            .iter()
            .find(|a| a.cValue > 0 && std::ffi::CStr::from_ptr(a.pszObjId.cast()).to_bytes() == OID)
            .map(|a| std::slice::from_raw_parts((*a.rgValue).pbData, (*a.rgValue).cbData as usize))?
    };
    Some(check_token(token, &signature)?.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_and_reads_der() {
        for len in [0, 5, 127, 128, 300, 70_000] {
            let content = vec![7u8; len];
            let mut data = der(4, &content);
            data.push(9);
            assert_eq!(read_der(&data), Some((4, &content[..], &[9][..])), "{len}");
        }
        assert_eq!(read_der(&[0x30, 0x85, 1, 1, 1, 1, 1]), None);
        assert_eq!(read_der(&[4, 5, 1]), None);
        assert_eq!((base64(b"a").as_str(), base64(b"ab").as_str(), base64(b"abc").as_str()), ("YQ==", "YWI=", "YWJj"));
    }

    #[test]
    #[ignore = "usa Internet"]
    fn adds_a_time_stamp() {
        let cert = crate::cert::test_certificate();
        let signed = sign(&cert, 0, &[b"hola", b" mundo"], 32 << 10).expect("firma");
        assert_eq!(stamped_time(&signed), None);
        let tsa = Tsa { url: "http://timestamp.digicert.com".into(), ..Tsa::default() };
        let stamped = stamp_time(&signed, &tsa).expect("sella");
        let time = stamped_time(&stamped).expect("lleva sello");
        assert_eq!(time.format("yyyyMMdd"), Moment::now().format("yyyyMMdd"));
        println!("{} bytes", stamped.len());
    }
}
