#!/bin/sh
set +x
set -eu
umask 077
LC_ALL=C; export LC_ALL
here=$(CDPATH='' cd "$(dirname "$0")" && pwd)
fail() { printf '%s\n' "$1" >&2; exit 1; }
prompt=''; output=''; model=${YARPNEURO_IMAGE_MODEL:-${BIFROST_IMAGE_MODEL:-openai/gpt-6.1-terra}}
while [ "$#" -gt 0 ]; do
    [ "$#" -ge 2 ] || fail 'Не хватает аргумента.'
    case $1 in --prompt-file) prompt=$2 ;; --out) output=$2 ;; --model) model=$2 ;; *) fail 'Неизвестный аргумент.' ;; esac
    shift 2
done
case $model in ''|*[!a-zA-Z0-9._/-]*) fail 'Недопустимое имя модели.' ;; esac
[ -f "$prompt" ] && [ -r "$prompt" ] || fail 'Не удалось прочитать файл запроса.'
size=$(wc -c < "$prompt")
[ "$size" -gt 0 ] && [ "$size" -le 32000 ] || fail 'Размер файла запроса должен быть от 1 до 32000 байт.'
case $output in *.png) ;; *) fail 'Укажите путь к новому PNG-файлу.' ;; esac
[ ! -e "$output" ] && [ ! -L "$output" ] || fail 'Файл результата уже существует.'
out_dir=$(dirname "$output")
[ -d "$out_dir" ] || fail 'Каталог для изображения не существует.'
key_path=${HOME:?}/.yarpneuro-desktop/chatgpt-gateway-key
if [ ! -f "$key_path" ] && [ -f "$HOME/.bifrost-desktop/chatgpt-gateway-key" ]; then key_path=$HOME/.bifrost-desktop/chatgpt-gateway-key; fi
[ -f "$key_path" ] && [ -r "$key_path" ] || fail 'Ключ YarpNeuro не найден. Запустите настройку ChatGPT Desktop.'
key=$(cat "$key_path")
case $key in ''|*[!\!-\~]*|*\'*|*\"*|[Bb][Ee][Aa][Rr][Ee][Rr]*) fail 'Сохранённый ключ YarpNeuro имеет неверный формат.' ;; esac
task_temp=$(mktemp -d "${TMPDIR:-/tmp}/yarpneuro-image.XXXXXXXX") || fail 'Не удалось создать временный каталог.'
output_temp=''
cleanup() { [ -z "$output_temp" ] || rm -f "$output_temp"; rm -rf "$task_temp"; }
trap cleanup EXIT
trap 'exit 1' HUP INT TERM
{
    printf '{"model":"%s","input":"' "$model"
    od -An -v -tu1 "$prompt" | awk '{ for (i = 1; i <= NF; i++) { n = $i + 0; if (n == 34) printf "\\\""; else if (n == 92) printf "\\\\"; else if (n < 32) printf "\\u%04x", n; else printf "%c", n } }'
    printf '","tools":[{"type":"image_generation"}],"stream":false}'
} > "$task_temp/request.json"
escaped_key=$(printf '%s' "$key" | sed 's/\\/\\\\/g')
if ! printf 'header = "x-bf-vk: %s"\n' "$escaped_key" | curl -q --config - --silent --show-error --fail --connect-timeout 15 --max-time 300 --header 'Content-Type: application/json' --data-binary "@$task_temp/request.json" --output "$task_temp/response.json" 'https://neuro.tfcp.ru/v1/responses'; then
    fail 'Запрос к YarpNeuro не выполнен. Проверьте сеть, права ключа и поддержку генерации изображений.'
fi
awk -f "$here/response.awk" "$task_temp/response.json" > "$task_temp/image.b64" || fail 'Шлюз не вернул изображение в ожидаемом формате.'
output_temp=$(mktemp "$out_dir/.yarpneuro-image.XXXXXXXX") || fail 'Не удалось подготовить файл изображения.'
case $(uname -s) in Darwin) base64 -D < "$task_temp/image.b64" > "$output_temp" 2>/dev/null || fail 'Некорректные данные изображения.' ;; *) base64 -d < "$task_temp/image.b64" > "$output_temp" 2>/dev/null || fail 'Некорректные данные изображения.' ;; esac
signature=$(od -An -tx1 -N8 "$output_temp" | tr -d ' \n')
[ "$signature" = 89504e470d0a1a0a ] || fail 'Шлюз вернул данные, которые не являются PNG.'
ln "$output_temp" "$output" 2>/dev/null || fail 'Не удалось сохранить новый файл изображения.'
rm -f "$output_temp"; output_temp=''
printf 'Изображение сохранено: %s\n' "$output"
