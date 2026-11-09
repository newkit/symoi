#!/bin/sh
# Prepares the disposable test target (testenv/Containerfile) for the
# playbook tests of the web server, cleanup, Proxmox and firewall tasks:
#   podman cp testenv symoi-target:/tmp/testenv
#   podman exec symoi-target sh /tmp/testenv/prepare-test-target.sh
# Real nginx (TLS certificate expiring in 10 days) and Apache (port 8081),
# stub commands for Proxmox VE / pfSense / OPNsense, old temp files and a fake
# package in the apt cache. Never run this on a real server.
set -e
apt-get update -qq >/dev/null
DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends nginx apache2 openssl >/dev/null

# nginx with TLS on 8443, certificate valid for 10 days
mkdir -p /etc/ssl/symo
openssl req -x509 -newkey rsa:2048 -nodes -days 10 -subj "/CN=test.example" \
    -keyout /etc/ssl/symo/test.key -out /etc/ssl/symo/test.crt 2>/dev/null
cat > /etc/nginx/sites-enabled/symo-tls <<'CONF'
server {
    listen 8443 ssl;
    server_name test.example www.test.example;
    ssl_certificate /etc/ssl/symo/test.crt;
    ssl_certificate_key /etc/ssl/symo/test.key;
}
CONF
nginx -t >/dev/null 2>&1 && (nginx || true)

# access log entries for the usage statistics: 45 x 200, 5 x 502
i=0
while [ $i -lt 50 ]; do
  status=200; [ $((i % 10)) -eq 9 ] && status=502
  echo "10.0.0.$((i % 4)) - - [09/Nov/2026:10:$((10 + i)):00 +0000] \"GET /page$((i % 3)) HTTP/1.1\" $status 512 \"-\" \"test\"" >> /var/log/nginx/access.log
  i=$((i + 1))
done

# apache on 8081 (nginx owns 80)
sed -i 's/^Listen 80$/Listen 8081/' /etc/apache2/ports.conf
sed -i 's/<VirtualHost \*:80>/<VirtualHost *:8081>/' /etc/apache2/sites-enabled/000-default.conf
apachectl start >/dev/null 2>&1 || true

# Proxmox VE / pfSense / OPNsense stubs
install -m 755 /tmp/testenv/stubs/pvesh /usr/local/bin/pvesh
mkdir -p /etc/pve
for f in pfctl ifconfig pfSsh.php php opnsense-version pluginctl; do install -m 755 /tmp/testenv/stubs/$f /usr/local/sbin/$f; done
echo "pfSense" > /etc/platform
echo "2.7.2-RELEASE" > /etc/version
echo "1" > /etc/version.patch

# something to clean up
head -c 2000000 /dev/urandom > /var/cache/apt/archives/fake-package_1.0_amd64.deb
mkdir -p /tmp/old-build && head -c 300000 /dev/urandom > /tmp/old-build/artifact.bin
head -c 100000 /dev/urandom > /var/tmp/stale.dat
touch -d '20 days ago' /tmp/old-build/artifact.bin /var/tmp/stale.dat /tmp/old-build
head -c 1000 /dev/urandom > /tmp/fresh.tmp
echo "test target prepared"
