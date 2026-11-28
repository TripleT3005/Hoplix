#!/bin/bash
set -euo pipefail

# Settings

state=/state
config="$state/garage.toml"
bucket=hoplix-test
key_name=hoplix-test
endpoint="${HOPLIX_S3_ENDPOINT:-http://127.0.0.1:2910}"

random_hex() {
    od -An -N"$1" -tx1 /dev/urandom | tr -d ' \n'
}

garage_cli() {
    garage -c "$config" "$@"
}

# Configuration

umask 077
if [ ! -f "$config" ]; then
    echo "generating a new Garage configuration in the state folder"
    cat > "$config" <<EOF
metadata_dir = "/var/lib/garage/meta"
data_dir = "/var/lib/garage/data"
db_engine = "lmdb"
replication_factor = 1
rpc_bind_addr = "[::]:3901"
rpc_public_addr = "127.0.0.1:3901"
rpc_secret = "$(random_hex 32)"

[s3_api]
s3_region = "garage"
api_bind_addr = "[::]:3900"
root_domain = ".s3.localhost"

[admin]
api_bind_addr = "[::]:3903"
admin_token = "$(random_hex 32)"
EOF
fi

# Server

rm -f /run/hoplix-ready
garage -c "$config" server &
server=$!
trap 'kill -TERM "$server" 2>/dev/null || true; wait "$server" || true; exit 0' TERM INT

for _ in $(seq 1 150); do
    if garage_cli status >/dev/null 2>&1; then
        break
    fi
    sleep 0.2
done

# Layout

if garage_cli status | grep -q 'NO ROLE ASSIGNED'; then
    node=$(garage_cli node id -q | cut -d '@' -f 1)
    version=$(garage_cli layout show | sed -n 's/.*[Cc]urrent cluster layout version: *\([0-9]*\).*/\1/p')
    garage_cli layout assign -z local -c 1G "$node"
    garage_cli layout apply --version $((${version:-0} + 1))
fi

# Bucket and key

garage_cli bucket info "$bucket" >/dev/null 2>&1 || garage_cli bucket create "$bucket"
if [ -f "$state/test.env" ]; then
    if ! garage_cli key info "$key_name" >/dev/null 2>&1; then
        echo "importing the key from test.env"
        access_key=$(sed -n 's/^HOPLIX_S3_ACCESS_KEY=//p' "$state/test.env")
        secret=$(sed -n 's/^HOPLIX_S3_SECRET=//p' "$state/test.env")
        garage_cli key import --yes -n "$key_name" "$access_key" "$secret" >/dev/null
        garage_cli bucket allow --read --write --owner "$bucket" --key "$key_name" >/dev/null
        unset secret
    fi
else
    if garage_cli key info "$key_name" >/dev/null 2>&1; then
        details=$(garage_cli key info --show-secret "$key_name")
    else
        details=$(garage_cli key create "$key_name")
    fi
    access_key=$(sed -n 's/^Key ID: *//p' <<<"$details" | head -n 1)
    secret=$(sed -n 's/^Secret key: *//p' <<<"$details" | head -n 1)
    garage_cli bucket allow --read --write --owner "$bucket" --key "$key_name" >/dev/null
    cat > "$state/test.env.tmp" <<EOF
HOPLIX_S3_ENDPOINT=$endpoint
HOPLIX_S3_REGION=garage
HOPLIX_S3_BUCKET=$bucket
HOPLIX_S3_ACCESS_KEY=$access_key
HOPLIX_S3_SECRET=$secret
EOF
    mv "$state/test.env.tmp" "$state/test.env"
    unset details secret
fi

touch /run/hoplix-ready
echo "Garage is running with the bucket $bucket"
wait "$server"
