# Firma Perú en Rust

Adaptación interna a Rust del programa de escritorio Firma Perú, que estaba hecho en Java. Firma documentos PDF, de uno
en uno o carpetas completas, con el DNI electrónico o un token.

> **No es la versión oficial** ni está acreditada ante la IOFE. Los logos pertenecen a sus entidades: este repositorio
> debe seguir siendo privado.

## Qué hace

- Firma titular, por encargo, visto bueno, numerada, recepción, notificación y firmas propias, con o sin posición.
- Firma en bloque de varios documentos.
- La firma titular puede llevar el logo del Gobierno Regional, el escudo del Perú o el visto (los dos últimos, de
  ReFirma).
- Verificación de firmas con la lista de confianza del Indecopi.
- Certificados: ver los instalados, leer los del DNI electrónico y eliminar solo los caducados.

## DNI electrónico

Cada PC necesita el controlador de [RENIEC](https://identidad.reniec.gob.pe/dni-electronico), que no se incluye:

| DNIe | Instalador |
|------|------------|
| 1.0 y 2.0 | `RENIEC-DNIe.exe` |
| 3.0 | IDplug Classic, de 64 bits (pide el número CAN) |

## Compilar

Hace falta Windows de 64 bits, Rust y Python. Para el instalador, además, WiX 3.14 y Git Bash.

```bash
cargo test
cargo run --bin FirmaPeru
instalador/crear.sh      # deja en dist/ la carpeta portátil y el MSI
```

## Carpetas

| Carpeta | Contenido |
|---------|-----------|
| `src/` | Programa y `firma-cli`, la versión de consola |
| `recursos/` | Configuración `FirmaPe`, iconos y letras |
| `instalador/` | Creación del MSI |
| `vendor/` | PDFium y sus licencias |
| `capturas/` | Imágenes de la interfaz, con datos ficticios |
| `tests/fixtures/` | PDF y certificados ficticios para las pruebas |

## Pendiente de probar

- Lectura y firma con DNI electrónicos reales de cada versión.
- Eliminar un certificado caducado instalado en Windows.
