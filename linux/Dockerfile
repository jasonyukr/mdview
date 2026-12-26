# Builds and tests mdview on Linux with a virtual display.
FROM rust:1-trixie
RUN apt-get update && apt-get install -y --no-install-recommends \
    libgtk-3-dev libwebkit2gtk-4.1-dev xvfb xauth xdotool imagemagick dbus-x11 desktop-file-utils fonts-noto-cjk fonts-dejavu \
 && rm -rf /var/lib/apt/lists/*
WORKDIR /src
