#!/usr/bin/env bash
set -euo pipefail

# Deploy Dalang static website to Ubuntu 24.04 VPS (31.58.103.49)
# Usage: bash deploy-vps.sh [domain_or_server_name]

SERVER_NAME="${1:-31.58.103.49}"
WEB_ROOT="/var/www/dalang"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

echo "==> Memastikan Nginx terpasang..."
export DEBIAN_FRONTEND=noninteractive
apt-get update -y
apt-get install -y nginx

echo "==> Menyalin file website ke ${WEB_ROOT}..."
mkdir -p "${WEB_ROOT}/assets"
cp -f "${SCRIPT_DIR}/index.html" "${WEB_ROOT}/index.html"
cp -f "${SCRIPT_DIR}/styles.css" "${WEB_ROOT}/styles.css"
cp -f "${SCRIPT_DIR}/app.js" "${WEB_ROOT}/app.js"
cp -f "${SCRIPT_DIR}/assets/logo.jpeg" "${WEB_ROOT}/assets/logo.jpeg"
chown -R www-data:www-data "${WEB_ROOT}"
chmod -R 755 "${WEB_ROOT}"

echo "==> Menulis konfigurasi Nginx..."
cat > /etc/nginx/sites-available/dalang <<EOF
server {
    listen 80 default_server;
    listen [::]:80 default_server;
    server_name ${SERVER_NAME};

    root ${WEB_ROOT};
    index index.html;

    gzip on;
    gzip_types text/plain text/css application/javascript image/svg+xml;

    location /assets/ {
        expires 7d;
        add_header Cache-Control "public, immutable";
    }

    location / {
        try_files \$uri \$uri/ /index.html;
    }
}
EOF

ln -sf /etc/nginx/sites-available/dalang /etc/nginx/sites-enabled/dalang
rm -f /etc/nginx/sites-enabled/default

nginx -t
systemctl enable nginx
systemctl reload nginx

echo "==> Selesai! Website Dalang aktif di http://${SERVER_NAME}"
