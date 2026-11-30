#!/bin/sh
# Un `bw` de mentira para las pruebas de GodRemote: contesta como la
# herramienta de Bitwarden (mismos mensajes, mismo JSON) a lo poco que
# GodRemote le pide. Su estado va en ficheros de su carpeta:
#   estado         unauthenticated, locked o unlocked
#   lista.json     lo que imprime «list items»
#   item-<id>.json lo que imprime «get item <id>»
#   llamadas       cada llamada: argumentos, BW_SESSION y si llegó la
#                  contraseña maestra (sin su valor)
dir=$(dirname "$0")
state=$(cat "$dir/estado" 2>/dev/null || echo locked)
key="bGxhdmUtZGUtcHJ1ZWJhLTAxMjM0NTY3ODlhYmNkZWY="
printf '%s|session=%s|master=%s|nointeraction=%s\n' "$*" "${BW_SESSION:-}" \
    "${GODREMOTE_BW_MASTER:+si}" "${BW_NOINTERACTION:-}" >> "$dir/llamadas"
valid() { [ "$state" = unlocked ] && [ "${BW_SESSION:-}" = "$key" ]; }
case "$1" in
    --version) echo "2026.11.1" ;;
    status)
        if [ "$state" = unauthenticated ]; then
            echo '{"serverUrl":null,"lastSync":null,"status":"unauthenticated"}'
        elif valid; then
            echo '{"serverUrl":"https://vault.example","lastSync":"2026-11-29T21:13:11.374Z","userEmail":"ana@example.com","userId":"8dff022c-ea01-46fc-a426-c49f07e0117f","status":"unlocked"}'
        else
            echo '{"serverUrl":"https://vault.example","lastSync":"2026-11-29T21:13:11.374Z","userEmail":"ana@example.com","userId":"8dff022c-ea01-46fc-a426-c49f07e0117f","status":"locked"}'
        fi ;;
    unlock)
        if [ "$state" = unauthenticated ]; then
            echo "You are not logged in." >&2; exit 1
        fi
        if [ "$2 $3 $4" != "--raw --passwordenv GODREMOTE_BW_MASTER" ] || [ -n "$5" ]; then
            echo "argumentos inesperados" >&2; exit 1
        fi
        if [ "${GODREMOTE_BW_MASTER:-}" = "maestra de Bitwarden ñ" ]; then
            echo unlocked > "$dir/estado"
            printf '%s' "$key"
        else
            echo "ERROR bitwarden_crypto::keys::master_key: error=The decryption operation failed" >&2
            echo "" >&2
            echo "Cryptography error, The decryption operation failed" >&2
            exit 1
        fi ;;
    sync)
        if valid; then echo "Syncing complete."; else echo "Vault is locked." >&2; exit 1; fi ;;
    list)
        if valid; then cat "$dir/lista.json"; else echo "Vault is locked." >&2; exit 1; fi ;;
    get)
        if [ "$state" = unauthenticated ]; then echo "You are not logged in." >&2; exit 1; fi
        if ! valid; then echo "Vault is locked." >&2; exit 1; fi
        if [ -f "$dir/item-$3.json" ]; then cat "$dir/item-$3.json"; else echo "Not found." >&2; exit 1; fi ;;
    lock)
        if [ "$state" != unauthenticated ]; then echo locked > "$dir/estado"; fi
        echo "Your vault is locked." ;;
    *)
        echo "error: unknown command '$1'" >&2; exit 1 ;;
esac
