#!/bin/sh
set -eu

# Certificate

. /opt/hoplix/certificate.sh

# Configuration

cp /opt/hoplix/nginx.conf /etc/nginx/conf.d/default.conf
sed -i 's/^user .*;/user www-data;/' /etc/nginx/nginx.conf

exec /docker-entrypoint.sh nginx -g 'daemon off;'
