#!/usr/bin/env bash
# Prueba los paquetes de una versión como los usaría quien los descarga: los
# instala, abre lo instalado y comprueba que pinta su ventana.
#
#   empaquetado/probar.sh <linux|macos|windows> <carpeta-paquetes> <capturas>
#
# <carpeta-paquetes> es la que deja empaquetar.sh; en <capturas> quedan las de
# las ventanas. Lo usa el CI, en una máquina que se tira al acabar. A mano, en
# una de pruebas: instala GodRemote y lo quita (si ya está instalado, no sigue).
set -euo pipefail

sistema="$1"
paquetes="$(cd "$2" && pwd)"
mkdir -p "$3"
capturas="$(cd "$3" && pwd)"
raiz="$(cd "$(dirname "$0")/.." && pwd)"
# (Sin el retorno de carro que deja git en las copias de Windows.)
version="$(tr -d '\r' < "$raiz/Cargo.toml" | sed -n 's/^version = "\([^"]*\)".*/\1/p' | head -n 1)"
# (La ruta de verdad: en macOS la temporal pasa por un enlace, y hdiutil la
# quiere como la monta.)
trabajo="$(cd "$(mktemp -d)" && pwd -P)"
montada=""

limpiar() {
  [ -z "$montada" ] || hdiutil detach -force "$montada" > /dev/null 2>&1 || true
  rm -rf "$trabajo"
}
trap limpiar EXIT

paso() {
  echo "== $1"
}

fallo() {
  if [ "${GITHUB_ACTIONS:-}" = true ]; then
    echo "::error title=Prueba de los paquetes ($sistema)::${1//\%/%25}"
  else
    echo "Fallo: $1" >&2
  fi
  exit 1
}

# Ejecuta una orden y la corta si no ha terminado a tiempo (sale con 124).
con_plazo() {  # con_plazo <segundos> <orden…>
  local segundos="$1" pid
  shift
  if command -v timeout > /dev/null 2>&1; then
    timeout --kill-after=10 "$segundos" "$@"
    return
  fi
  # macOS no trae «timeout».
  "$@" &
  pid=$!
  while kill -0 "$pid" 2> /dev/null; do
    if [ "$segundos" -le 0 ]; then
      kill "$pid" 2> /dev/null || true
      sleep 2
      kill -9 "$pid" 2> /dev/null || true
      wait "$pid" 2> /dev/null || true
      return 124
    fi
    segundos=$((segundos - 1))
    sleep 1
  done
  wait "$pid"
}

# Lo instalado: dice la versión que es y se abre de verdad, pinta su ventana,
# guarda una captura y se cierra solo (src/ui/probe.rs).
abrir() {  # abrir <ejecutable> <identificador> <lanzador>
  local ejecutable="$1" id="$2" lanzador="$3" captura="$capturas/instalado-$2-$sistema.png" dice
  paso "$ejecutable: qué versión es"
  dice="$(con_plazo 30 "$ejecutable" --version)" || fallo "$ejecutable --version no ha contestado bien."
  case "$dice" in
    "GodRemote $version "*) echo "$dice" ;;
    *) fallo "$ejecutable dice que es «${dice}», y tendría que ser la $version." ;;
  esac
  paso "$ejecutable: abrirlo"
  mkdir -p "$trabajo/perfil-$id"
  # (El lanzador, sin comillas: son varias palabras, o ninguna.)
  con_plazo 90 $lanzador env GODREMOTE_HOME="$trabajo/perfil-$id" GODREMOTE_CAPTURA="$captura" "$ejecutable" ||
    fallo "$ejecutable, recién instalado, no se ha abierto bien (código $?; los de la prueba de arranque están en src/ui/probe.rs)."
  [ -s "$captura" ] || fallo "$ejecutable, recién instalado, no ha dejado la captura de su ventana."
}

linux() {
  local visible="$1" id="$2"
  local deb="$paquetes/${visible}_${version}_amd64.deb" instalada
  # (El plazo va dentro de sudo: desde fuera no podría pararlo.)
  local apt="timeout --kill-after=10 300 env DEBIAN_FRONTEND=noninteractive apt-get -q -y -o Dpkg::Use-Pty=0"
  [ "$(id -u)" -eq 0 ] || apt="sudo $apt"
  if dpkg-query -W -f '${Status}' "$id" 2> /dev/null | grep -q 'ok installed'; then
    fallo "$id ya está instalado aquí: esto es para una máquina de pruebas."
  fi
  paso "Instalar $(basename "$deb")"
  $apt install --no-install-recommends "$deb" ||
    fallo "apt no ha podido instalar $(basename "$deb") (código $?): mira si pide una dependencia que no existe."
  instalada="$(dpkg-query -W -f '${Version}' "$id")"
  [ "$instalada" = "$version" ] || fallo "Ha quedado instalada la versión $instalada de $id, y tendría que ser la $version."
  abrir "/usr/bin/$id" "$id" "xvfb-run -a"
  paso "Quitar $id"
  $apt remove "$id" || fallo "apt no ha podido quitar $id (código $?)."
}

# hdiutil contesta a veces «recurso ocupado»: se reintenta, con esperas.
insistir() {  # insistir <orden…>
  local intento
  for intento in 1 2 3 4 5; do
    if "$@"; then return 0; fi
    echo "Ha fallado «$*» (intento $intento)" >&2
    sleep $((intento * 3))
  done
  return 1
}

macos() {
  local visible="$1" id="$2"
  local nombre="${visible//-/ }" dmg="$paquetes/$visible-macos-universal.dmg"
  local imagen="$trabajo/imagen-$id" destino="$trabajo/Aplicaciones-$id"
  paso "Montar $(basename "$dmg") y copiar la aplicación"
  mkdir -p "$imagen" "$destino"
  insistir con_plazo 120 hdiutil attach -nobrowse -readonly -mountpoint "$imagen" "$dmg" ||
    fallo "No se ha podido montar $(basename "$dmg")."
  montada="$imagen"
  [ -d "$imagen/$nombre.app" ] || fallo "En $(basename "$dmg") no está «$nombre.app»."
  con_plazo 120 ditto "$imagen/$nombre.app" "$destino/$nombre.app" ||
    fallo "No se ha podido copiar «$nombre.app» desde la imagen."
  insistir con_plazo 60 hdiutil detach "$imagen" || fallo "No se ha podido desmontar $(basename "$dmg")."
  montada=""
  paso "Comprobar la firma de «$nombre.app»"
  con_plazo 120 codesign --verify --deep --strict --verbose=2 "$destino/$nombre.app" ||
    fallo "La firma de «$nombre.app» no vale una vez copiada: un Mac con Apple Silicon no la abriría."
  abrir "$destino/$nombre.app/Contents/MacOS/$visible" "$id" ""
}

windows() {
  local visible="$1" id="$2"
  # El instalador, y todo lo que hace la aplicación con él al actualizarse.
  powershell.exe -NoProfile -ExecutionPolicy Bypass \
    -File "$(cygpath -w "$raiz/empaquetado/windows/probar.ps1")" \
    -Instalador "$(cygpath -w "$paquetes/$visible-windows-x64-instalador.exe")" \
    -Ejecutable "$visible.exe" -Id "$id" -Version "$version" -Capturas "$(cygpath -w "$capturas")"
}

for edicion in "GodRemote|godremote" "GodRemote-ssh-reforzado|godremote-reforzado"; do
  "$sistema" "${edicion%|*}" "${edicion#*|}"
done
echo "Los paquetes se instalan y se abren."
