<div align="center">
  <h1>FFConverter</h1>
  <p>Локальный видеоконвертер для Windows и Linux на базе FFmpeg.</p>
  <p>
    <a href="https://github.com/TheWhitely/FFConverter/releases/latest"><strong>Скачать последнюю версию</strong></a>
  </p>
</div>

![Интерфейс FFConverter](docs/screenshot.png)

## Возможности

- Предпросмотр видео и перемотка по мультитрек-таймлайну с магнитным притяжением.
- Обрезка фрагмента с перекодированием или без него.
- Две VFX-дорожки с возможностью добавить третью; повторные клипы размытия, скорости и цветокоррекции с переносом между дорожками.
- H.264, HEVC и AV1; кодирование на CPU, NVIDIA NVENC и Intel Quick Sync.
- Контейнеры MP4, MKV, MOV и WebM, включая сохранение исходного формата.
- Изменение разрешения и кадрирование.
- Отдельная громкость и отключение каждой аудиодорожки.
- Извлечение фрагмента звука в MP3, M4A, FLAC, WAV или OGG со смешиванием выбранных дорожек.
- Экспорт текущего кадра, последовательности PNG/JPG и GIF.
- Портативная работа без установки.

## Запуск на Linux

Скачайте `FFConverter-linux-x86_64.AppImage`, разрешите выполнение и откройте файл. Сборка рассчитана на Ubuntu 24.04 или современный совместимый дистрибутив x86_64. FFmpeg и FFprobe входят в AppImage.

```bash
chmod +x FFConverter-linux-x86_64.AppImage
./FFConverter-linux-x86_64.AppImage
```

Если FUSE недоступен, запустите `APPIMAGE_EXTRACT_AND_RUN=1 ./FFConverter-linux-x86_64.AppImage`. Чтобы открывать видео из файлового менеджера, включите «Открыть через FFConverter» в настройках. Храните AppImage по тому же пути после включения пункта. Настройки и кэш находятся в `$XDG_CONFIG_HOME/local.ffconverter` и `$XDG_CACHE_HOME/local.ffconverter`. Значения по умолчанию — `~/.config` и `~/.cache`.

Приложение проверяет аппаратные кодировщики пробным кодированием. Для NVENC и Intel Quick Sync нужны совместимые видеокарта и драйверы. Для автообновления нужен доступ на запись в папку AppImage.

В Wayland-сеансе с драйвером NVIDIA приложение использует XWayland при его наличии для плавного масштабирования предпросмотра. Аппаратное декодирование сохраняется. Если необходим Wayland-бэкенд, запустите AppImage с `GDK_BACKEND=wayland`.

## Запуск на Windows

1. Откройте [последний релиз](https://github.com/TheWhitely/FFConverter/releases/latest).
2. Скачайте `FFConverter-portable.zip` и распакуйте архив.
3. Запустите `FFConverter.exe` из папки `FFConverter`.

FFmpeg и FFprobe уже включены в архив. Настройки и кэш хранятся в папке `data` рядом с программой. Открытие видео через контекстное меню Windows включается в настройках.

Приложение сообщает о новой версии после проверки обновлений. Скачивание, замена файлов и перезапуск выполняются только после подтверждения. Пользовательские настройки при обновлении сохраняются.

## Сборка AppImage

Для сборки на Ubuntu 24.04 нужны Rust, Node.js с npm и системные зависимости.

```bash
sudo apt install build-essential curl file wget xz-utils libwebkit2gtk-4.1-dev \
  libayatana-appindicator3-dev librsvg2-dev patchelf libfuse2t64 \
  gstreamer1.0-plugins-base gstreamer1.0-plugins-good gstreamer1.0-gl \
  gstreamer1.0-plugins-bad gstreamer1.0-libav
scripts/build-appimage.sh
```

Скрипт загружает FFmpeg из [FFmpeg Builds](https://github.com/BtbN/FFmpeg-Builds), проверяет SHA-256 и сохраняет AppImage и его контрольную сумму в `dist/`. Для повторной сборки с уже скачанным архивом задайте `FFCONVERTER_FFMPEG_ARCHIVE`.

## Сборка для Windows

Требуются Windows, Rust, Microsoft C++ Build Tools и Tauri CLI 2. Для сборки также нужны Windows-сборки `ffmpeg.exe` и `ffprobe.exe`, например из [BtbN FFmpeg Builds](https://github.com/BtbN/FFmpeg-Builds/releases).

```powershell
git clone https://github.com/TheWhitely/FFConverter.git
cd FFConverter
cargo install tauri-cli --version 2
```

Поместите `ffmpeg.exe` и `ffprobe.exe` в `runtime`, затем выполните:

```powershell
cargo check --manifest-path src-tauri/Cargo.toml
cargo tauri build --no-bundle
cargo build --release --manifest-path src-tauri/Cargo.toml --bin updater
```

Основной исполняемый файл появится в `src-tauri/target/release/ffconverter.exe`, помощник обновления — в `src-tauri/target/release/updater.exe`.

