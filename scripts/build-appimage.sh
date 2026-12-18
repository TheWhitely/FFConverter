#!/usr/bin/env bash
set -euo pipefail

cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.."
if [[ $(uname -s) != Linux || $(uname -m) != x86_64 ]]; then
    echo 'Для сборки FFConverter AppImage требуется Linux x86_64.' >&2
    exit 1
fi

tools_dir="$PWD/.tools"
runtime_dir="$tools_dir/appimage-runtime"
mkdir -p "$runtime_dir" dist
archive_name=ffmpeg-master-latest-linux64-gpl.tar.xz
archive="${FFCONVERTER_FFMPEG_ARCHIVE:-$tools_dir/$archive_name}"
base_url=https://github.com/BtbN/FFmpeg-Builds/releases/download/latest
if [[ -z ${FFCONVERTER_FFMPEG_ARCHIVE:-} ]]; then
    curl -fsSL --retry 3 "$base_url/checksums.sha256" -o "$tools_dir/ffmpeg-checksums.sha256"
    if ! (cd "$tools_dir" && awk -v file="$archive_name" '$2 == file || $2 == "*" file' ffmpeg-checksums.sha256 | sha256sum --check --status); then
        curl -fsSL --retry 3 "$base_url/$archive_name" -o "$archive.partial"
        mv -- "$archive.partial" "$archive"
        (cd "$tools_dir" && awk -v file="$archive_name" '$2 == file || $2 == "*" file' ffmpeg-checksums.sha256 | sha256sum --check)
    fi
fi

ffmpeg_package=${archive_name%.tar.xz}
tar -xJf "$archive" -C "$runtime_dir" --strip-components=1 \
    "$ffmpeg_package/bin/ffmpeg" "$ffmpeg_package/bin/ffprobe" "$ffmpeg_package/LICENSE.txt"
mv -- "$runtime_dir/LICENSE.txt" "$runtime_dir/FFmpeg-LICENSE.txt"
chmod 755 "$runtime_dir/bin/ffmpeg" "$runtime_dir/bin/ffprobe"
"$runtime_dir/bin/ffmpeg" -version | sed -n '1p'
"$runtime_dir/bin/ffprobe" -version | sed -n '1p'

bundle_config='{"bundle":{"resources":{"../.tools/appimage-runtime/bin/ffmpeg":"runtime/ffmpeg","../.tools/appimage-runtime/bin/ffprobe":"runtime/ffprobe","../.tools/appimage-runtime/FFmpeg-LICENSE.txt":"runtime/FFmpeg-LICENSE.txt"}}}'
export APPIMAGE_EXTRACT_AND_RUN=1
npx --yes --package @tauri-apps/cli@2.12.4 tauri build --bundles appimage --config "$bundle_config" -- --locked

version=$(sed -n 's/^appVersion = "\(.*\)"$/\1/p' src-tauri/Cargo.toml)
image="${CARGO_TARGET_DIR:-src-tauri/target}/release/bundle/appimage/FFConverter_${version}_amd64.AppImage"
install -m 755 "$image" dist/FFConverter-linux-x86_64.AppImage
(cd dist && sha256sum FFConverter-linux-x86_64.AppImage > FFConverter-linux-x86_64.AppImage.sha256)
