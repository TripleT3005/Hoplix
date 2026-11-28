#!/bin/sh
set -eu

# Settings

state=/state
prefix="${HOPLIX_ENV_PREFIX:?}"
user=demo

occ() {
    php /var/www/html/occ "$@"
}

# Demo user

OC_PASS="$HOPLIX_DEMO_PASSWORD" occ user:add --password-from-env --display-name Demo "$user"
app_password=$(OC_PASS="$HOPLIX_DEMO_PASSWORD" occ user:auth-tokens:add --password-from-env --name hoplix-tests "$user" | tail -n 1)

# Client settings

umask 077
cat > "$state/test.env.tmp" <<EOF
${prefix}_ADMIN_USER=$NEXTCLOUD_ADMIN_USER
${prefix}_ADMIN_PASSWORD=$NEXTCLOUD_ADMIN_PASSWORD
${prefix}_DEMO_USER=$user
${prefix}_DEMO_PASSWORD=$HOPLIX_DEMO_PASSWORD
${prefix}_HTTP_URL=$HOPLIX_HTTP_URL
${prefix}_HTTPS_URL=$HOPLIX_HTTPS_URL
${prefix}_DEMO_APP_PASSWORD=$app_password
EOF
mv "$state/test.env.tmp" "$state/test.env"
echo "Nextcloud user $user is ready"
