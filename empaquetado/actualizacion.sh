#!/usr/bin/env bash
# El fichero con el que las copias instaladas de GodRemote se actualizan
# solas: qué paquetes trae una versión, con su tamaño y su suma, y la firma
# que demuestra quién la publica.
#
#   empaquetado/actualizacion.sh hacer <carpeta-paquetes> [etiqueta]
#   empaquetado/actualizacion.sh firmar <carpeta-paquetes>
#
# «hacer» escribe `actualizacion.json` en la carpeta donde están juntos los
# paquetes de los tres sistemas, los que deja empaquetar.sh. Si falta alguno,
# o hay un fichero que no conoce, falla y dice cuál. Con la etiqueta (vX.Y.Z)
# comprueba además que es la de la versión que se ha empaquetado.
#
# «firmar» deja al lado `actualizacion.json.sig`, hecha con la clave privada
# de la variable CLAVE_ACTUALIZACIONES, y la comprueba con las públicas de
# claves-actualizacion.pub, que son las que llevan dentro los ejecutables. Sin
# la privada, o sin ninguna pública, no firma: lo avisa y termina bien.
#
# Hacen falta jq y ssh-keygen. Lo usa el CI, y sirve igual a mano.
set -euo pipefail

raiz="$(cd "$(dirname "$0")/.." && pwd)"
publicas="empaquetado/claves-actualizacion.pub"
# Para qué es la firma. Va dentro de ella y la aplicación la exige: así nadie
# puede hacer pasar por una versión otra cosa firmada con la misma clave.
espacio="godremote-actualizacion"
trabajo="$(mktemp -d)"
trap 'rm -rf "$trabajo"' EXIT

# En el CI, un fallo y un aviso salen también en la página de la ejecución:
# anotados y en su resumen. Sin eso, un trabajo que solo avisa sale en verde y
# hay que abrir su registro para enterarse.
anotar() {  # anotar <error|warning> <texto>
  if [ "${GITHUB_ACTIONS:-}" = true ]; then
    echo "::$1 title=Actualización automática::${2//\%/%25}"
    if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then
      printf '### Actualización automática: %s\n\n%s\n\n' \
        "$([ "$1" = error ] && echo fallo || echo aviso)" "$2" >> "$GITHUB_STEP_SUMMARY"
    fi
  else
    echo "$2" >&2
  fi
}

fallo() {
  anotar error "$1"
  exit 1
}

# El secreto se corrige sin tocar el código: basta con repetir el trabajo.
fallo_secreto() {  # fallo_secreto <qué le pasa a la clave del secreto>
  fallo "La clave del secreto CLAVE_ACTUALIZACIONES $1 Corrígelo y repite este trabajo («Re-run failed jobs» en la página de la ejecución)."
}

# Los paquetes de una versión: edición|sistema|tipo|fichero. Los nombres los
# pone empaquetar.sh; si allí cambia uno, cambia también aquí (lo comprueba
# tests/publicacion.rs).
paquetes() {  # paquetes <versión>
  local edicion nombre
  for edicion in "completa|GodRemote" "reforzada|GodRemote-ssh-reforzado"; do
    nombre="${edicion#*|}"
    edicion="${edicion%|*}"
    echo "$edicion|windows-x64|instalador|$nombre-windows-x64-instalador.exe"
    echo "$edicion|windows-x64|zip|$nombre-windows-x64.zip"
    echo "$edicion|linux-x64|deb|${nombre}_$1_amd64.deb"
    echo "$edicion|linux-x64|tar.gz|$nombre-linux-x64.tar.gz"
    echo "$edicion|macos-universal|dmg|$nombre-macos-universal.dmg"
    echo "$edicion|macos-universal|tar.gz|$nombre-macos-universal.tar.gz"
  done
}

hacer() {  # hacer <carpeta> [etiqueta]
  local carpeta="$1" etiqueta="${2:-}"
  local version lista edicion sistema tipo fichero ruta tamano suma
  local nombres=$'\n' faltan="" sobran="" mal=""

  version="$(sed -n 's/^version = "\([^"]*\)".*/\1/p' "$raiz/Cargo.toml" | head -n 1)"
  # La aplicación busca la versión que dice la etiqueta: si el fichero habla de
  # otra, no lo acepta.
  if [ -n "$etiqueta" ] && [ "$etiqueta" != "v$version" ]; then
    fallo "La etiqueta es $etiqueta, pero lo empaquetado es la versión $version, la de Cargo.toml: nadie podría actualizarse a ella. Tienen que ser la misma."
  fi

  lista="$(paquetes "$version")"
  while IFS='|' read -r edicion sistema tipo fichero; do
    nombres="$nombres$fichero"$'\n'
    [ -s "$carpeta/$fichero" ] || faltan="$faltan, $fichero"
  done <<< "$lista"
  for ruta in "$carpeta"/*; do
    fichero="${ruta##*/}"
    case "$fichero" in
      # Lo que acompaña a los paquetes (y el asterisco de una carpeta vacía).
      SHA256SUMS.txt | actualizacion.json | actualizacion.json.sig | '*') continue ;;
    esac
    case "$nombres" in
      *$'\n'"$fichero"$'\n'*) ;;
      *) sobran="$sobran, $fichero" ;;
    esac
  done
  [ -z "$faltan" ] || mal=" Faltan (o están vacíos): ${faltan#, }."
  [ -z "$sobran" ] || mal="$mal No se conocen: ${sobran#, }."
  if [ -n "$mal" ]; then
    fallo "Los paquetes no son los de la versión $version.$mal Los nombres tienen que ser los mismos en empaquetar.sh y en actualizacion.sh."
  fi

  while IFS='|' read -r edicion sistema tipo fichero; do
    tamano="$(wc -c < "$carpeta/$fichero")"
    suma="$(sha256sum < "$carpeta/$fichero")"
    jq -n --arg edicion "$edicion" --arg sistema "$sistema" --arg tipo "$tipo" \
      --arg fichero "$fichero" --argjson tamano "$tamano" --arg sha256 "${suma%% *}" \
      '{$edicion, $sistema, $tipo, $fichero, $tamano, $sha256}'
  done <<< "$lista" > "$trabajo/paquetes"
  jq -s --arg version "$version" '{formato: 1, $version, paquetes: .}' "$trabajo/paquetes" \
    > "$carpeta/actualizacion.json"
  cat "$carpeta/actualizacion.json"
}

# Lee las claves públicas y las deja como las quiere ssh-keygen para comprobar
# una firma: «quién tipo clave», una por línea.
leer_publicas() {  # leer_publicas <salida>
  local tipo cuerpo _resto linea=0
  : > "$1"
  while read -r tipo cuerpo _resto || [ -n "$tipo" ]; do
    linea=$((linea + 1))
    case "$tipo" in "" | "#"*) continue ;; esac
    echo "$tipo $cuerpo" > "$trabajo/una.pub"
    if [ "$tipo" != ssh-ed25519 ] || ! ssh-keygen -l -f "$trabajo/una.pub" > /dev/null 2>&1; then
      fallo "La línea $linea de $publicas no es una clave pública Ed25519 entera («ssh-ed25519 AAAA… comentario», todo en la misma línea)."
    fi
    echo "godremote $tipo $cuerpo" >> "$1"
  done < <(tr -d '\r' < "$raiz/$publicas")
}

# Escribe la clave privada como la quiere ssh-keygen, venga pegada como venga:
# sin el último salto de línea, con los de Windows o con espacios alrededor
# (así, tal cual, no la lee).
escribir_privada() {  # escribir_privada <texto> <salida>
  local marca="OPENSSH PRIVATE KEY-----" cuerpo
  case "$1" in
    *"-----BEGIN $marca"*"-----END $marca"*) ;;
    *"ssh-ed25519 AAAA"*)
      fallo_secreto "es la mitad pública. Tiene que ser la privada: el fichero que se llama igual, pero sin «.pub»." ;;
    *)
      # (Sin citar las marcas: el CI tapa en su registro cada línea del secreto.)
      fallo_secreto "no está entera, o no es una clave privada de OpenSSH. Tiene que ir el fichero completo, con su primera línea (-----BEGIN…) y la última (-----END…)." ;;
  esac
  cuerpo="${1#*-----BEGIN "$marca"}"
  cuerpo="${cuerpo%%-----END "$marca"*}"
  (
    umask 077
    printf '%s\n' "-----BEGIN $marca" "${cuerpo//[[:space:]]/}" "-----END $marca" > "$2"
  )
}

firmar() {  # firmar <carpeta>
  local json="$1/actualizacion.json"
  local firmantes="$trabajo/firmantes" privada="$trabajo/clave"
  local consecuencia="Las copias de GodRemote ya instaladas no podrán instalarla solas: avisarán de ella con el enlace a la página, como hasta ahora."
  local secreto publica tipo cuerpo _resto
  # Que no la hereden las órdenes que vienen después.
  secreto="${CLAVE_ACTUALIZACIONES:-}"
  unset CLAVE_ACTUALIZACIONES

  [ -s "$json" ] || fallo "No hay $json: primero, «actualizacion.sh hacer»."
  # Una firma de otra vez no vale para este fichero.
  rm -f "$json.sig"

  leer_publicas "$firmantes"
  if [ -z "${secreto//[[:space:]]/}" ]; then
    anotar warning "Versión sin firmar: el repositorio no tiene el secreto CLAVE_ACTUALIZACIONES. $consecuencia"
    return
  fi

  escribir_privada "$secreto" "$privada"
  if ! publica="$(ssh-keygen -y -P '' -f "$privada" 2> "$trabajo/error")"; then
    if grep -q passphrase "$trabajo/error"; then
      fallo_secreto "tiene contraseña, y aquí no hay quien la escriba. Se le quita con «ssh-keygen -p -f <fichero>»: sigue siendo la misma clave."
    fi
    fallo_secreto "no se puede leer: puede que se pegara a medias."
  fi
  read -r tipo cuerpo _resto <<< "$publica"
  [ "$tipo" = ssh-ed25519 ] || fallo_secreto "es de tipo $tipo, y tiene que ser ssh-ed25519."
  if [ ! -s "$firmantes" ]; then
    anotar warning "Versión sin firmar: $publicas no tiene ninguna clave, así que esta versión tampoco sabrá comprobar las siguientes. La que corresponde al secreto es «$tipo ${cuerpo}». $consecuencia"
    return
  fi
  if ! grep -qxF "godremote $tipo $cuerpo" "$firmantes"; then
    fallo_secreto "no es ninguna de las de $publicas: ninguna copia de GodRemote aceptaría una versión firmada con ella. Su mitad pública es «$tipo ${cuerpo}»."
  fi

  ssh-keygen -Y sign -f "$privada" -n "$espacio" "$json"
  rm -f "$privada"
  if ! ssh-keygen -Y verify -f "$firmantes" -I godremote -n "$espacio" -s "$json.sig" < "$json"; then
    rm -f "$json.sig"
    fallo "La firma recién hecha no pasa la comprobación con $publicas: no se publica."
  fi
}

case "${1:-}:$#" in
  hacer:2 | hacer:3) hacer "${@:2}" ;;
  firmar:2) firmar "$2" ;;
  *)
    sed -n '2,19p' "$0" >&2
    exit 2
    ;;
esac
