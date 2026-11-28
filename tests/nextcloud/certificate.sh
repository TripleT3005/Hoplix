#!/bin/sh

# Certificate

if [ ! -f /state/server/tls-key.pem ] || [ ! -f /state/cert.pem ]; then
    echo "generating a self-signed certificate for localhost and 127.0.0.1"
    (
        umask 077
        mkdir -p /state/server
        openssl req -x509 -newkey rsa:3072 -nodes -days 3650 -subj "/CN=localhost" \
            -addext "subjectAltName=DNS:localhost,IP:127.0.0.1" \
            -addext "basicConstraints=critical,CA:FALSE" \
            -addext "keyUsage=critical,digitalSignature,keyEncipherment" \
            -addext "extendedKeyUsage=serverAuth" \
            -keyout /state/server/tls-key.pem -out /state/cert.pem.tmp 2>/dev/null
        chmod 644 /state/cert.pem.tmp
        mv /state/cert.pem.tmp /state/cert.pem
    )
fi
