# Base

FROM debian:13

LABEL project="hoplix" \
      purpose="Linux desktop over RDP for GUI tests"

ENV DEBIAN_FRONTEND=noninteractive

# Packages

RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        ca-certificates locales sudo procps less nano \
        dbus dbus-x11 \
        xrdp xorgxrdp xserver-xorg-core x11-xserver-utils xauth \
        xfce4-session xfwm4 xfce4-panel xfdesktop4 xfce4-settings thunar xfce4-terminal \
        adwaita-icon-theme \
        libgl1-mesa-dri mesa-vulkan-drivers libvulkan1 libegl1 mesa-utils vulkan-tools \
        libxkbcommon0 libxkbcommon-x11-0 libwayland-client0 libx11-xcb1 libxcursor1 libxi6 libxrandr2 \
        fonts-dejavu fonts-noto-core \
        gnome-keyring libpam-gnome-keyring gcr libsecret-1-0 libsecret-tools \
        openssh-client \
        xvfb imagemagick x11-utils \
    && rm -rf /var/lib/apt/lists/*

# Locale

RUN sed -i -e 's/^# *en_US.UTF-8/en_US.UTF-8/' -e 's/^# *de_DE.UTF-8/de_DE.UTF-8/' /etc/locale.gen \
    && locale-gen \
    && update-locale LANG=en_US.UTF-8

ENV LANG=en_US.UTF-8

# User and session

RUN useradd -m -s /bin/bash demo \
    && printf '%s\n' \
        '#!/bin/sh' \
        'export XDG_SESSION_DESKTOP=xfce' \
        'export XDG_CURRENT_DESKTOP=XFCE' \
        'export XDG_RUNTIME_DIR=/tmp/runtime-$(id -u)' \
        'mkdir -p -m 700 "$XDG_RUNTIME_DIR"' \
        'eval "$(gnome-keyring-daemon --start --components=secrets)"' \
        'export GNOME_KEYRING_CONTROL' \
        'exec startxfce4' \
        > /home/demo/.xsession \
    && chmod 755 /home/demo/.xsession \
    && mkdir -p /home/demo/Desktop /home/demo/test-files \
    && chown -R demo:demo /home/demo \
    && printf '%s\n' \
        'auth optional pam_gnome_keyring.so' \
        'session optional pam_gnome_keyring.so auto_start' \
        >> /etc/pam.d/xrdp-sesman

# Scripts

COPY entrypoint.sh install-hoplix.sh /usr/local/sbin/
RUN chmod 755 /usr/local/sbin/entrypoint.sh /usr/local/sbin/install-hoplix.sh

EXPOSE 3389

VOLUME ["/state"]

ENTRYPOINT ["/usr/local/sbin/entrypoint.sh"]
