#!/usr/bin/env bash
set -euo pipefail

# Deploy Dalang static website to Ubuntu 24.04 VPS (31.58.103.49)
# Usage: bash deploy-vps.sh [domain_or_server_name]

SERVER_NAME="${1:-dalangharness.web.id www.dalangharness.web.id 31.58.103.49}"
if [[ ! "${SERVER_NAME}" =~ ^[a-zA-Z0-9.\ _-]+$ ]]; then
  echo "SERVER_NAME tidak valid." >&2
  exit 1
fi
WEB_ROOT="/var/www/dalang"
API_DIR="/opt/dalang-web"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

echo "==> Memastikan Nginx & Python3 terpasang..."
export DEBIAN_FRONTEND=noninteractive
apt-get update -y
apt-get install -y nginx python3

echo "==> Menyalin file website ke ${WEB_ROOT}..."
mkdir -p "${WEB_ROOT}/assets"
cp -f "${SCRIPT_DIR}/index.html" "${WEB_ROOT}/index.html"
cp -f "${SCRIPT_DIR}/plugins.html" "${WEB_ROOT}/plugins.html"
cp -f "${SCRIPT_DIR}/privacy.html" "${WEB_ROOT}/privacy.html"
cp -f "${SCRIPT_DIR}/terms.html" "${WEB_ROOT}/terms.html"
cp -f "${SCRIPT_DIR}/styles.css" "${WEB_ROOT}/styles.css"
cp -f "${SCRIPT_DIR}/app.js" "${WEB_ROOT}/app.js"
cp -f "${SCRIPT_DIR}/auth.js" "${WEB_ROOT}/auth.js"
cp -f "${SCRIPT_DIR}/plugins.js" "${WEB_ROOT}/plugins.js"
cp -rf "${SCRIPT_DIR}/assets/." "${WEB_ROOT}/assets/"
chown -R www-data:www-data "${WEB_ROOT}"
chmod -R 755 "${WEB_ROOT}"

echo "==> Menyalin backend API ke ${API_DIR}..."
mkdir -p "${API_DIR}" /var/lib/dalang-web
cp -f "${SCRIPT_DIR}/backend/server.py" "${API_DIR}/server.py"
chown -R www-data:www-data "${API_DIR}" /var/lib/dalang-web
chmod 750 /var/lib/dalang-web
cp -f "${SCRIPT_DIR}/backend/dalang-api.service" /etc/systemd/system/dalang-api.service
systemctl daemon-reload
systemctl enable dalang-api
systemctl restart dalang-api

echo "==> Memasang konfigurasi Nginx..."
sed "s|server_name .*;|server_name ${SERVER_NAME};|" "${SCRIPT_DIR}/backend/nginx-dalang.conf" > /etc/nginx/sites-available/dalang

ln -sf /etc/nginx/sites-available/dalang /etc/nginx/sites-enabled/dalang
rm -f /etc/nginx/sites-enabled/default

nginx -t
systemctl enable nginx
systemctl reload nginx

echo "==> Selesai! Website Dalang aktif di http://${SERVER_NAME}"
