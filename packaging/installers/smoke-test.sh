#!/usr/bin/env bash
# Installs a finished build on a throwaway CI machine, and checks that the app starts and stays open.
# Usage: smoke-test.sh <folder with the installers> <folder for pictures of the screen>
set -euo pipefail
mkdir -p "$2"
screens=$(cd "$2" && pwd)
cd "$1"

# A picture shows what a running process can't, such as a blank window.
picture() {
  case "$RUNNER_OS" in
    Linux) import -window root "$screens/$1.png" ;;
    macOS) screencapture -x "$screens/$1.png" ;;
    Windows)
      SCREEN_FILE=$(cygpath -w "$screens/$1.png") powershell -NoProfile -Command '
        Add-Type -AssemblyName System.Windows.Forms, System.Drawing
        $area = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
        $image = New-Object System.Drawing.Bitmap $area.Width, $area.Height
        [System.Drawing.Graphics]::FromImage($image).CopyFromScreen($area.Location, [System.Drawing.Point]::Empty, $area.Size)
        $image.Save($env:SCREEN_FILE)'
      ;;
  esac
}

stays_open() {
  local pid=$1 name=$2
  sleep 15
  if ! kill -0 "$pid" 2>/dev/null; then
    echo "$name closed by itself" >&2
    exit 1
  fi
  echo "$name is still open after 15 seconds"
  picture "$name" || echo "::warning::No picture of $name"
  # On the empty Linux screen, anything but a few colours is the app's window.
  if [ "$RUNNER_OS" = Linux ] && [ "$(convert "$screens/$name.png" -format %k info:)" -lt 100 ]; then
    echo "$name shows no window, or a blank one" >&2
    exit 1
  fi
  kill "$pid"
  wait "$pid" 2>/dev/null || true
  if [ "$RUNNER_OS" = Linux ]; then pkill -x nex-remote || true; fi
}

case "$RUNNER_OS" in
  Linux)
    sudo apt-get install -y xvfb imagemagick "./Nex-Remote-linux-x64.deb"
    export DISPLAY=:99
    Xvfb :99 -screen 0 1440x900x24 &
    server=$!
    sleep 2
    # A session bus of its own, as after logging in. The machine's own bus can't start the desktop
    # portal without a screen, and the window then waits 25 seconds for it.
    dbus-run-session -- nex-remote &
    stays_open $! deb
    chmod +x Nex-Remote-linux-x64.AppImage
    APPIMAGE_EXTRACT_AND_RUN=1 dbus-run-session -- ./Nex-Remote-linux-x64.AppImage &
    stays_open $! AppImage
    rpm -qpl Nex-Remote-linux-x64.rpm | grep -qx /usr/bin/nex-remote
    kill "$server"
    ;;
  macOS)
    volume=$(mktemp -d)
    hdiutil attach -nobrowse -readonly -mountpoint "$volume" Nex-Remote-macos-universal.dmg
    cp -R "$volume/Nex Remote.app" /Applications/
    hdiutil detach "$volume"
    app="/Applications/Nex Remote.app"
    # Without a valid seal, macOS calls a downloaded app damaged and offers no way to open it.
    codesign --verify --deep --strict --verbose=2 "$app"
    lipo "$app/Contents/MacOS/nex-remote" -verify_arch arm64 x86_64
    "$app/Contents/MacOS/nex-remote" &
    stays_open $! macOS
    ;;
  Windows)
    ./Nex-Remote-windows-x64-setup.exe //S
    "$LOCALAPPDATA/Nex Remote/nex-remote.exe" &
    stays_open $! Windows
    ;;
esac
