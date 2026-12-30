#!/usr/bin/env bash
# Crea en dist/ la carpeta portátil y el MSI. Uso: [WIX=<carpeta de WiX 3.14>] instalador/crear.sh
set -euo pipefail
cd "$(dirname "$0")/.."
wix=${WIX:-$LOCALAPPDATA/Programs/WiX}
[ -d "$wix/bin" ] && wix=$wix/bin
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
# Sin las rutas de quien compila; al definir RUSTFLAGS hay que repetir lo de .cargo/config.toml.
casa=$(cygpath -w "$HOME")
export RUSTFLAGS="-C target-feature=+crt-static --remap-path-prefix=$casa\\.cargo=cargo --remap-path-prefix=$casa\\.rustup=rustup"
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$PWD/target}
python herramientas/suave.py cargo build --release --locked
portatil=dist/FirmaPeru-$version
mkdir -p "$portatil"
cp "$CARGO_TARGET_DIR"/release/{FirmaPeru,firma-cli}.exe vendor/pdfium.dll "$portatil/"
cp -r recursos/FirmaPe "$portatil/"
if grep -aqF "$casa" "$portatil"/*.{exe,dll}; then echo "Hay rutas personales en la entrega"; exit 1; fi
# Nada de lo que se entrega puede depender de algo que falte en una PC recién instalada.
PYTHONUTF8=1 python instalador/dependencias.py "$portatil"
PYTHONUTF8=1 python instalador/licencias.py "$portatil/licencias.txt"
obj=$(mktemp -d); trap 'rm -rf "$obj"' EXIT
w=$(cygpath -w "$obj"); raiz=$(cygpath -w "$PWD")
PYTHONUTF8=1 python instalador/archivos.py "$portatil" "$w\\archivos.wxs"
"$wix/candle.exe" -nologo -arch x64 "-dVersion=$version" "-dRaiz=$raiz" "-dDist=$raiz\\dist\\FirmaPeru-$version" \
    -out "$w\\" instalador/firmaperu.wxs "$w\\archivos.wxs"
"$wix/light.exe" -nologo -ext WixUIExtension -cultures:es-es -spdb \
    -out "dist/FirmaPeru-$version-x64.msi" "$w\\firmaperu.wixobj" "$w\\archivos.wixobj"
# Lo que lee el programa para saber si hay una versión nueva. Se publica junto al MSI.
{
    echo "version=$version"
    echo "sha256=$(sha256sum "dist/FirmaPeru-$version-x64.msi" | cut -d' ' -f1)"
    echo
    cat instalador/novedades.txt
} > dist/actualizacion.txt
ls -la "$portatil" "dist/FirmaPeru-$version-x64.msi" dist/actualizacion.txt
