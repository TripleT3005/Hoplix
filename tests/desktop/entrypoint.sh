#!/bin/sh
set -eu

# Password

state=/state
password_file="$state/demo-password.txt"

if [ ! -s "$password_file" ]; then
    echo "generating a new password for demo in the state folder"
    (
        umask 077
        tr -dc 'ABCDEFGHJKLMNPQRSTUVWXabcdefghijkmnopqrstuvwx23456789' < /dev/urandom | head -c 20 > "$password_file"
    )
fi
printf 'demo:%s\n' "$(cat "$password_file")" | chpasswd

# Hoplix

if [ -f "$state/package/hoplix" ]; then
    rm -rf /opt/hoplix
    mkdir -p /opt/hoplix
    cp -a "$state/package/." /opt/hoplix/
    /usr/local/sbin/install-hoplix.sh
fi

# Services

mkdir -p /run/dbus
install -d -m 1777 /tmp/.ICE-unix /tmp/.X11-unix
rm -f /run/dbus/pid /var/run/xrdp/*.pid /var/run/xrdp-sesman.pid /run/xrdp/*.pid
dbus-daemon --system --fork

/usr/sbin/xrdp-sesman
exec /usr/sbin/xrdp --nodaemon
