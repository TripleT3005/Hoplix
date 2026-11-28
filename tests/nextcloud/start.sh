#!/bin/sh
set -eu

# Paths

state=/state
server="$state/server"
prefix="${HOPLIX_ENV_PREFIX:?}"
config=/var/www/html/config/config.php

# Credentials

random_hex() {
    openssl rand -hex "$1"
}

previous_value() {
    sed -n "s/^${prefix}_$1=//p" "$state/test.env" 2>/dev/null | head -n 1
}

installed() {
    [ -f "$config" ] && grep -q "'installed' => true" "$config"
}

umask 077
mkdir -p "$server"
if [ ! -f "$server/secrets.env" ]; then
    if installed; then
        admin_password=$(previous_value ADMIN_PASSWORD)
        demo_password=$(previous_value DEMO_PASSWORD)
        if [ -z "$admin_password" ] || [ -z "$demo_password" ]; then
            echo "Nextcloud is installed, but $state has no credentials; remove the data volume to start over" >&2
            exit 1
        fi
    else
        echo "generating new credentials in the state folder"
        admin_password=$(random_hex 16)
        demo_password=$(random_hex 16)
    fi
    printf 'ADMIN_PASSWORD=%s\nDEMO_PASSWORD=%s\n' "$admin_password" "$demo_password" > "$server/secrets.env"
fi
. "$server/secrets.env"

export NEXTCLOUD_ADMIN_USER=admin
export NEXTCLOUD_ADMIN_PASSWORD="$ADMIN_PASSWORD"
export HOPLIX_DEMO_PASSWORD="$DEMO_PASSWORD"
unset ADMIN_PASSWORD DEMO_PASSWORD

if ! su -s /bin/sh www-data -c "test -w '$state'"; then
    chown www-data:www-data "$state"
fi

# Hooks

install -d /docker-entrypoint-hooks.d/post-installation
install -m 755 /opt/hoplix/post-installation.sh /docker-entrypoint-hooks.d/post-installation/50-hoplix.sh

# HTTPS

if [ "${HOPLIX_APACHE_TLS:-0}" = 1 ]; then
    . /opt/hoplix/certificate.sh
    install -d -m 755 /etc/hoplix/tls
    install -m 600 "$server/tls-key.pem" /etc/hoplix/tls/key.pem
    install -m 644 "$state/cert.pem" /etc/hoplix/tls/cert.pem
    sed -i \
        -e 's#^\(\s*SSLCertificateFile\s\).*#\1/etc/hoplix/tls/cert.pem#' \
        -e 's#^\(\s*SSLCertificateKeyFile\s\).*#\1/etc/hoplix/tls/key.pem#' \
        /etc/apache2/sites-available/default-ssl.conf
    a2enmod -q ssl
    a2ensite -q default-ssl
fi

exec /entrypoint.sh "$@"
