#!/bin/sh
set -e

# Program

cd /opt/hoplix
chmod 755 hoplix hoplix-cli
ln -sf /opt/hoplix/hoplix /usr/local/bin/hoplix
ln -sf /opt/hoplix/hoplix-cli /usr/local/bin/hoplix-cli

# Icons and menu

for size in 16 32 64 128 256; do
    install -D -m 644 "icons/icon-$size.png" "/usr/share/icons/hicolor/${size}x${size}/apps/hoplix.png"
done
install -D -m 644 icons/icon.svg /usr/share/icons/hicolor/scalable/apps/hoplix.svg
gtk-update-icon-cache -f /usr/share/icons/hicolor 2>/dev/null || true
install -m 644 hoplix.desktop /usr/share/applications/hoplix.desktop
install -o demo -g demo -m 755 hoplix.desktop /home/demo/Desktop/hoplix.desktop
rm -rf icons hoplix.desktop
chown -R root:root /opt/hoplix
