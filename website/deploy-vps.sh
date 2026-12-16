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
cp -f "${SCRIPT_DIR}/theme.js" "${WEB_ROOT}/theme.js"
cp -f "${SCRIPT_DIR}/site.js" "${WEB_ROOT}/site.js"
cp -f "${SCRIPT_DIR}/docs.html" "${WEB_ROOT}/docs.html"
cp -f "${SCRIPT_DIR}/robots.txt" "${WEB_ROOT}/robots.txt"
cp -f "${SCRIPT_DIR}/sitemap.xml" "${WEB_ROOT}/sitemap.xml"
cp -f "${SCRIPT_DIR}/llms.txt" "${WEB_ROOT}/llms.txt"
cp -f "${SCRIPT_DIR}/site.webmanifest" "${WEB_ROOT}/site.webmanifest"
cp -rf "${SCRIPT_DIR}/assets/." "${WEB_ROOT}/assets/"
chown -R root:www-data "${WEB_ROOT}"
find "${WEB_ROOT}" -type d -exec chmod 755 {} +
find "${WEB_ROOT}" -type f -exec chmod 644 {} +

echo "==> Menyalin backend API ke ${API_DIR}..."
if ! id -u dalang-api >/dev/null 2>&1; then
  useradd --system --no-create-home --shell /usr/sbin/nologin dalang-api
fi
mkdir -p "${API_DIR}" /var/lib/dalang-web
cp -f "${SCRIPT_DIR}/backend/server.py" "${API_DIR}/server.py"
cp -f "${SCRIPT_DIR}/backend/curated_catalog.json" "${API_DIR}/curated_catalog.json"
chown -R root:www-data "${API_DIR}"
chmod 755 "${API_DIR}"
chmod 644 "${API_DIR}/server.py" "${API_DIR}/curated_catalog.json"
chown -R dalang-api:dalang-api /var/lib/dalang-web
chmod 750 /var/lib/dalang-web
cp -f "${SCRIPT_DIR}/backend/dalang-api.service" /etc/systemd/system/dalang-api.service
systemctl daemon-reload
systemctl enable dalang-api
systemctl restart dalang-api

echo "==> Memasang konfigurasi Nginx..."
NGINX_SITE="/etc/nginx/sites-available/dalang"
if [[ -f "${NGINX_SITE}" ]]; then
  BACKUP_SITE="${NGINX_SITE}.bak.$(date +%Y%m%d%H%M%S)"
  cp -f "${NGINX_SITE}" "${BACKUP_SITE}"
  echo "    Backup konfigurasi Nginx lama: ${BACKUP_SITE}"
fi

CERT_FULLCHAIN="/etc/letsencrypt/live/dalangharness.web.id/fullchain.pem"
CERT_PRIVKEY="/etc/letsencrypt/live/dalangharness.web.id/privkey.pem"
if [[ -f "${CERT_FULLCHAIN}" && -f "${CERT_PRIVKEY}" ]]; then
  echo "    Sertifikat TLS Let's Encrypt terdeteksi; mempertahankan konfigurasi HTTPS + redirect 301."
  cat > "${NGINX_SITE}" <<EOF
limit_req_zone \$binary_remote_addr zone=dalang_api:10m rate=30r/m;

server {
    listen 80 default_server;
    listen [::]:80 default_server;
    server_name ${SERVER_NAME};
    return 301 https://\$host\$request_uri;
}

server {
    listen 443 ssl http2;
    listen [::]:443 ssl http2;
    server_name ${SERVER_NAME};

    ssl_certificate ${CERT_FULLCHAIN};
    ssl_certificate_key ${CERT_PRIVKEY};

    root ${WEB_ROOT};
    index index.html;

    gzip on;
    gzip_types text/plain text/css application/javascript application/json image/svg+xml;

    add_header Strict-Transport-Security "max-age=31536000; includeSubDomains" always;
    add_header X-Content-Type-Options "nosniff" always;
    add_header X-Frame-Options "DENY" always;
    add_header Referrer-Policy "strict-origin-when-cross-origin" always;
    add_header Content-Security-Policy "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline' https://fonts.googleapis.com; font-src 'self' https://fonts.gstatic.com; img-src 'self' data:; connect-src 'self' https://api.github.com; object-src 'none'; base-uri 'self'; frame-ancestors 'none'; form-action 'self';" always;

    location /api/ {
        limit_req zone=dalang_api burst=20 nodelay;
        proxy_pass http://127.0.0.1:8787;
        proxy_http_version 1.1;
        proxy_set_header Host \$host;
        proxy_set_header X-Real-IP \$remote_addr;
        proxy_set_header X-Forwarded-For \$remote_addr;
        proxy_set_header X-Forwarded-Proto \$scheme;
    }

    location /assets/ {
        expires 7d;
        add_header Cache-Control "public, immutable";
        add_header Strict-Transport-Security "max-age=31536000; includeSubDomains" always;
        add_header X-Content-Type-Options "nosniff" always;
        add_header X-Frame-Options "DENY" always;
        add_header Referrer-Policy "strict-origin-when-cross-origin" always;
        add_header Content-Security-Policy "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline' https://fonts.googleapis.com; font-src 'self' https://fonts.gstatic.com; img-src 'self' data:; connect-src 'self' https://api.github.com; object-src 'none'; base-uri 'self'; frame-ancestors 'none'; form-action 'self';" always;
    }

    location = /plugins {
        try_files /plugins.html =404;
    }

    location / {
        try_files \$uri \$uri/ \$uri.html /index.html;
    }
}
EOF
  SITE_PROTO="https"
else
  sed "s|server_name .*;|server_name ${SERVER_NAME};|" "${SCRIPT_DIR}/backend/nginx-dalang.conf" > "${NGINX_SITE}"
  SITE_PROTO="http"
fi

ln -sf "${NGINX_SITE}" /etc/nginx/sites-enabled/dalang
rm -f /etc/nginx/sites-enabled/default

nginx -t
systemctl enable nginx
systemctl reload nginx

echo "==> Selesai! Website Dalang aktif di ${SITE_PROTO}://${SERVER_NAME}"
