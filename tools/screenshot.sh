#!/bin/sh
# Скриншоты стекла в песочнице Claude (Linux, без видеокарты: Xvfb + программный Vulkan lavapipe).
# Запуск: sh tools/screenshot.sh <папка для png>
#   SHOT_THEME=Dark|Light             тема (по умолчанию Dark)
#   SHOT_DESIGN=LiquidGlass|Material3 дизайн (по умолчанию LiquidGlass)
#   SHOT_SET=bar|all                  bar: только мини-плеер; all (по умолчанию): ещё главная, меню, окно,
#                                     «Сейчас играет» и настройки
#   SHOT_BIN=<файл>                   готовый отладочный бинарник вместо сборки (для снимков «до»)
# Результат: list.png (поверх прокрученного списка) и testbg.png (пёстрый тестовый фон) с крупными *_bar.png,
# при SHOT_SET=all ещё home, menu, dialog, nowplaying, settings.
# Тестовая музыка и фон рисуются во временной папке и в репозиторий не попадают.
# Это не Windows: шрифт не Segoe UI, Mica/Acrylic и трея нет, скорость отрисовки ни о чём не говорит.
# Кадры здесь медленные, поэтому паузы большие, а кнопка мыши держится 0,4 с.
set -e
[ -n "$1" ] || { echo "Нужна папка для png: sh tools/screenshot.sh /tmp/shots"; exit 2; }
mkdir -p "$1"
OUT=$(cd "$1" && pwd)
ROOT=$(cd "$(dirname "$0")/.." && pwd)
THEME=${SHOT_THEME:-Dark}
DESIGN=${SHOT_DESIGN:-LiquidGlass}
SET=${SHOT_SET:-all}

if ! command -v xdotool >/dev/null || [ ! -f /usr/share/vulkan/icd.d/lvp_icd.json ]; then
    apt-get update -qq
    DEBIAN_FRONTEND=noninteractive apt-get install -y -qq xvfb imagemagick xdotool mesa-vulkan-drivers libvulkan1 \
        libxkbcommon-x11-0 libxcursor1 libxrandr2 libxi6 libx11-xcb1 libgtk-3-dev libxdo-dev python3-pil >/dev/null
fi
if [ -z "$SHOT_BIN" ]; then
    [ -f /home/claude/env.sh ] && . /home/claude/env.sh
    (cd "$ROOT" && CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0 cargo build -q -p mcrate-app)
fi
BIN=${SHOT_BIN:-$ROOT/target/debug/mcrate-app}

TMP=$(mktemp -d)
XVFB=
cleanup() {
    pkill -x mcrate-app 2>/dev/null || true
    [ -n "$XVFB" ] && kill "$XVFB" 2>/dev/null
    rm -rf "$TMP"
}
trap cleanup EXIT INT TERM

# Музыка: тишина с названиями. Без обложек: с ними приложение в этой песочнице падает на запуске.
mkdir -p "$TMP/music"
i=0
for name in Неон Прибой Медь Полдень Лайм Закат Кварц Вишня Мята Гроза Янтарь Лёд Охра Сирень Коралл Туман \
    Искра Река Пепел Заря Глина Клён Соль Маяк; do
    i=$((i + 1))
    ffmpeg -v error -f lavfi -i anullsrc=r=22050:cl=mono -t 200 -c:a libmp3lame -b:a 32k \
        -metadata title="$name" -metadata artist="Тестовый исполнитель $((i % 5 + 1))" \
        "$TMP/music/$(printf %02d $i).mp3"
done

# Пёстрый фон 512x320 (сырые RGBA, размер как у обоев в theme/glass.rs).
python3 - "$TMP/bg.rgba" <<'EOF'
import sys
from PIL import Image, ImageDraw
im = Image.new("RGBA", (512, 320), (20, 22, 30, 255))
d = ImageDraw.Draw(im)
colors = [(235, 64, 52), (255, 170, 0), (250, 235, 80), (40, 200, 110), (30, 140, 245), (150, 80, 230), (240, 240, 240), (12, 12, 16)]
for i in range(-10, 30):  # косые полосы
    d.polygon([(i * 34, 0), (i * 34 + 22, 0), (i * 34 - 138, 320), (i * 34 - 160, 320)], fill=colors[i % len(colors)] + (255,))
for x, y, r, c in [(150, 262, 34, 4), (256, 290, 22, 0), (352, 255, 30, 2), (300, 232, 14, 6), (205, 296, 18, 3)]:
    d.ellipse((x - r, y - r, x + r, y + r), fill=colors[c] + (255,))
for y in range(8, 320, 24):  # тонкие линии: на них видно изгиб у кромки
    d.line((0, y, 512, y), fill=(255, 255, 255, 255), width=1)
open(sys.argv[1], "wb").write(im.tobytes())
EOF

export DISPLAY=:97
Xvfb $DISPLAY -screen 0 1180x760x24 >/dev/null 2>&1 &
XVFB=$!
sleep 2

# Запустить приложение с чистым профилем. $1: путь к тестовому фону или пусто.
start_app() {
    rm -rf "$TMP/home"
    mkdir -p "$TMP/home/.local/share/mcrate"
    printf '{"mcrate.graphics.v1": "(design:%s,theme:%s)"}\n' "$DESIGN" "$THEME" >"$TMP/home/.local/share/mcrate/app.ron"
    # Звуковой карты нет: «пустое» ALSA-устройство, чтобы трек играл и появился в плеере.
    printf 'pcm.!default { type plug\n slave { pcm { type null }\n format S16_LE\n rate 48000\n channels 2 } }\n' >"$TMP/alsa.conf"
    (
        export HOME="$TMP/home" ALSA_CONFIG_PATH="$TMP/alsa.conf" WGPU_BACKEND=vulkan VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json
        unset XDG_DATA_HOME
        [ -n "$1" ] && export MCRATE_TEST_BG="$1"
        exec "$BIN" "$TMP/music" >"$TMP/app.log" 2>&1
    ) &
    sleep 12
    pgrep -x mcrate-app >/dev/null || { echo "Приложение не запустилось:"; grep -v ^ALSA "$TMP/app.log" | head -20; exit 1; }
}

# click X Y [пауза после] [кнопка мыши]
click() { xdotool mousemove "$1" "$2" sleep 1.2 mousedown "${4:-1}" sleep 0.4 mouseup "${4:-1}" sleep "${3:-2}"; }

# Снимок окна и крупный план мини-плеера. Курсор уводим в угол, чтобы не было наведения.
shot() {
    xdotool mousemove 1176 4 sleep 2
    grab "$1"
    convert "$OUT/$1.png" -crop 720x180+342+580 +repage -resize 200% "$OUT/$1_bar.png"
}

# Снимок окна без перемещения курсора.
grab() {
    pgrep -x mcrate-app >/dev/null || { echo "Приложение упало:"; grep -v ^ALSA "$TMP/app.log" | head -20; exit 1; }
    import -window root "$OUT/$1.png"
    echo "$OUT/$1.png"
}

# Главная: курсор на второй карточке (видно наведение).
if [ "$SET" = all ]; then
    start_app ""
    xdotool mousemove 520 500 sleep 3
    grab home
    pkill -x mcrate-app
    sleep 2
fi

# Библиотека -> «Ваши загрузки» -> включить трек -> пауза -> прокрутить.
start_app ""
click 117 176 4
click 600 310 4
click 500 466 4
click 702 665 1 # пауза
xdotool mousemove 700 400
for _ in 1 2 3 4 5; do xdotool click 5 sleep 1; done
shot list

if [ "$SET" = all ]; then
    click 600 300 3 3 # меню трека правой кнопкой
    xdotool mousemove 700 332 sleep 2
    grab menu
    click 700 380 4 # «Добавить в плейлист»
    xdotool mousemove 1176 4 sleep 2
    grab dialog
    click 764 592 3 # «Закрыть»
    click 980 680 10 # «Сейчас играет»
    xdotool mousemove 1176 4 sleep 3
    grab nowplaying
    click 980 680 6
    click 46 52 8 # настройки
    click 600 108 8 # «Оформление»
    click 600 334 4 # «Параметры стекла»
    xdotool mousemove 900 480 sleep 3
    grab settings
fi
pkill -x mcrate-app
sleep 2

start_app "$TMP/bg.rgba"
shot testbg
