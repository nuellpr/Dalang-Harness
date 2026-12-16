#!/usr/bin/env bash
set -euo pipefail

# Deploy Dalang static website + Web API to Ubuntu 24.04 VPS (31.58.103.49)
# Usage: bash deploy-vps.sh [domain_or_server_name]
#
# Idempotent:
# - preserves a Certbot-managed nginx site (patches CSP/headers in place instead of overwriting)
# - preserves an existing systemd unit; installs the bundled unit only when missing
# - backs up server.py and the nginx site before touching them

SERVER_NAME="${1:-dalangharness.web.id www.dalangharness.web.id 31.58.103.49}"
if [[ ! "${SERVER_NAME}" =~ ^[a-zA-Z0-9.\ _-]+$ ]]; then
  echo "SERVER_NAME tidak valid." >&2
  exit 1
fi
WEB_ROOT="/var/www/dalang"
API_DIR="/opt/dalang-web"
DATA_DIR="/var/lib/dalang-web"
API_USER="www-data"
API_GROUP="www-data"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

CSP_HEADER='default-src '\''self'\''; script-src '\''self'\''; style-src '\''self'\'' '\''unsafe-inline'\'' https://fonts.googleapis.com; font-src '\''self'\'' https://fonts.gstatic.com; img-src '\''self'\'' data:; connect-src '\''self'\'' https://api.github.com; object-src '\''none'\''; base-uri '\''self'\''; frame-ancestors '\''none'\''; form-action '\''self'\'';'

echo "==> Memastikan Nginx & Python3 terpasang..."
export DEBIAN_FRONTEND=noninteractive
apt-get update -y
apt-get install -y nginx python3

echo "==> Menyalin file website ke ${WEB_ROOT}..."
mkdir -p "${WEB_ROOT}/assets"
for f in index.html plugins.html docs.html privacy.html terms.html styles.css \
         app.js auth.js plugins.js theme.js site.js \
         robots.txt sitemap.xml llms.txt site.webmanifest; do
  cp -f "${SCRIPT_DIR}/${f}" "${WEB_ROOT}/${f}"
done
cp -rf "${SCRIPT_DIR}/assets/." "${WEB_ROOT}/assets/"
chown -R "${API_USER}:${API_GROUP}" "${WEB_ROOT}"
find "${WEB_ROOT}" -type d -exec chmod 755 {} +
find "${WEB_ROOT}" -type f -exec chmod 644 {} +

echo "==> Menyalin backend API ke ${API_DIR}..."
mkdir -p "${API_DIR}" "${DATA_DIR}"
if [[ -f "${API_DIR}/server.py" ]]; then
  cp -a "${API_DIR}/server.py" "${API_DIR}/server.py.bak.$(date +%Y%m%d%H%M%S)"
fi
install -o "${API_USER}" -g "${API_GROUP}" -m 640 "${SCRIPT_DIR}/backend/server.py" "${API_DIR}/server.py"
install -o "${API_USER}" -g "${API_GROUP}" -m 640 "${SCRIPT_DIR}/backend/curated_catalog.json" "${API_DIR}/curated_catalog.json"
chown "${API_USER}:${API_GROUP}" "${API_DIR}"
chmod 750 "${API_DIR}"
chown -R "${API_USER}:${API_GROUP}" "${DATA_DIR}"
chmod 700 "${DATA_DIR}"

if [[ -f /etc/dalang-web/api.env ]] && ! grep -q '^DALANG_OTP_PEPPER=' /etc/dalang-web/api.env; then
  echo "==> Menambahkan DALANG_OTP_PEPPER ke /etc/dalang-web/api.env..."
  PEPPER="$(python3 -c 'import secrets; print(secrets.token_hex(32))')"
  printf '\nDALANG_OTP_PEPPER=%s\n' "${PEPPER}" >> /etc/dalang-web/api.env
fi

if [[ ! -f /etc/systemd/system/dalang-api.service ]]; then
  echo "==> Memasang unit systemd dalang-api.service..."
  cp -f "${SCRIPT_DIR}/backend/dalang-api.service" /etc/systemd/system/dalang-api.service
else
  echo "    Unit systemd yang ada dipertahankan."
fi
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

if [[ -f "${NGINX_SITE}" ]] && grep -q "managed by Certbot" "${NGINX_SITE}"; then
  echo "    Konfigurasi Certbot terdeteksi; mem-patch CSP/header di tempat (renewal tetap aman)."
  CSP_HEADER="${CSP_HEADER}" python3 - "${NGINX_SITE}" <<'PY'
import os
from pathlib import Path

path = Path(os.sys.argv[1])
s = path.read_text()
csp = os.environ["CSP_HEADER"]
changed = False

if "Content-Security-Policy" not in s:
    anchor = '    add_header Permissions-Policy "camera=(), microphone=(), geolocation=()" always;\n'
    if anchor in s:
        s = s.replace(anchor, anchor + f'    add_header Content-Security-Policy "{csp}" always;\n', 1)
        changed = True

old_assets = """    location /assets/ {
        expires 7d;
        add_header Cache-Control "public, immutable";
    }"""
new_assets = f"""    location /assets/ {{
        expires 7d;
        add_header Cache-Control "public, immutable";
        add_header Strict-Transport-Security "max-age=31536000; includeSubDomains" always;
        add_header X-Content-Type-Options "nosniff" always;
        add_header X-Frame-Options "DENY" always;
        add_header Referrer-Policy "strict-origin-when-cross-origin" always;
        add_header Permissions-Policy "camera=(), microphone=(), geolocation=()" always;
        add_header Content-Security-Policy "{csp}" always;
    }}"""
if old_assets in s:
    s = s.replace(old_assets, new_assets, 1)
    changed = True

if "application/manifest+json" not in s:
    s = s.replace(
        "gzip_types text/plain text/css application/javascript application/json image/svg+xml;",
        "gzip_types text/plain text/css application/javascript application/json image/svg+xml application/manifest+json application/xml text/xml;",
        1,
    )
    changed = True

if changed:
    path.write_text(s)
    print("    nginx config dipatch")
else:
    print("    nginx config sudah sesuai")
PY
  SITE_PROTO="https"
elif [[ -f "${CERT_FULLCHAIN}" && -f "${CERT_PRIVKEY}" ]]; then
  echo "    Sertifikat TLS Let's Encrypt terdeteksi; menulis konfigurasi HTTPS + redirect 301."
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
    gzip_types text/plain text/css application/javascript application/json image/svg+xml application/manifest+json application/xml text/xml;

    add_header Strict-Transport-Security "max-age=31536000; includeSubDomains" always;
    add_header X-Content-Type-Options "nosniff" always;
    add_header X-Frame-Options "DENY" always;
    add_header Referrer-Policy "strict-origin-when-cross-origin" always;
    add_header Permissions-Policy "camera=(), microphone=(), geolocation=()" always;
    add_header Content-Security-Policy "${CSP_HEADER}" always;

    location /api/ {
        limit_req zone=dalang_api burst=20 nodelay;
        proxy_pass http://127.0.0.1:8787;
        proxy_http_version 1.1;
        proxy_set_header Host \$host;
        proxy_set_header X-Real-IP \$remote_addr;
        proxy_set_header X-Forwarded-For \$proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto \$scheme;
    }

    location /assets/ {
        expires 7d;
        add_header Cache-Control "public, immutable";
        add_header Strict-Transport-Security "max-age=31536000; includeSubDomains" always;
        add_header X-Content-Type-Options "nosniff" always;
        add_header X-Frame-Options "DENY" always;
        add_header Referrer-Policy "strict-origin-when-cross-origin" always;
        add_header Permissions-Policy "camera=(), microphone=(), geolocation=()" always;
        add_header Content-Security-Policy "${CSP_HEADER}" always;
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
