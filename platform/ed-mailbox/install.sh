#!/bin/bash
# Installs fb-ed-mailbox on Fluxbee's mail server (docs/ed-system-mailbox-v1.md): the service that each
# installation's SY.admin calls to make, delete and list its EDs' mailboxes.
#
#   install.sh BINARY LISTEN DOMAIN
#     BINARY  the fb-ed-mailbox binary to install
#     LISTEN  an address of the internal network and a port, such as 10.10.10.70:8790; never 0.0.0.0
#             (the service is never open outside, and no entry machine forwards its port)
#     DOMAIN  the EDs' mail domain, such as ed.fluxbee.ai
#
# Again on a server that has it: the binary is replaced and the service restarted; its configuration
# (with the installations it serves) and its record of the mailboxes stay as they are.
# The mail server is the lab's: Dovecot's users file /etc/dovecot/users, the mail in /var/mail/vhosts
# owned by uid/gid 5000, and fb-mailbox, whose `rebuild` writes Postfix's map from the users file.
set -euo pipefail
BINARY="${1:?binary}"; LISTEN="${2:?listen address:port}"; DOMAIN="${3:?domain}"
case "$LISTEN" in 0.0.0.0:*|\[::\]:*|:*) echo "LISTEN must name an internal address" >&2; exit 2 ;; esac
command -v doveadm >/dev/null || { echo "doveadm missing: this is not the mail server" >&2; exit 2; }
[ -x /usr/local/sbin/fb-mailbox ] || { echo "fb-mailbox missing: this is not the lab's mail server" >&2; exit 2; }

install -m 0755 "$BINARY" /usr/local/sbin/fb-ed-mailbox
install -d -m 0700 /etc/fb-ed-mailbox /var/lib/fb-ed-mailbox

CONFIG=/etc/fb-ed-mailbox/config.json
if [ ! -f "$CONFIG" ]; then
  umask 077
  cat > "$CONFIG" <<EOF
{
  "listen": "$LISTEN",
  "domain": "$DOMAIN",
  "users_file": "/etc/dovecot/users",
  "mail_root": "/var/mail/vhosts",
  "mail_uid": 5000,
  "mail_gid": 5000,
  "hash_command": ["/usr/bin/doveadm", "pw", "-s", "SHA512-CRYPT"],
  "after_change": ["/usr/local/sbin/fb-mailbox", "rebuild"],
  "state_file": "/var/lib/fb-ed-mailbox/state.json",
  "installations": []
}
EOF
  echo "config written: $CONFIG (no installation yet: fb-ed-mailbox installation add NAME KEY_SHA256)"
else
  echo "config kept: $CONFIG"
fi

cat > /etc/systemd/system/fb-ed-mailbox.service <<'EOF'
[Unit]
Description=Fluxbee: the EDs' mailboxes (make, delete, list), for each installation's SY.admin
After=network-online.target dovecot.service postfix.service
Wants=network-online.target

[Service]
ExecStart=/usr/local/sbin/fb-ed-mailbox serve
Restart=on-failure
RestartSec=5
# It writes Dovecot's users file and Postfix's map, and makes or removes a mailbox's directory.
ProtectSystem=strict
ReadWritePaths=/etc/dovecot /etc/postfix /var/mail/vhosts /var/lib/fb-ed-mailbox
ProtectHome=yes
PrivateTmp=yes
NoNewPrivileges=yes

[Install]
WantedBy=multi-user.target
EOF
systemctl daemon-reload
systemctl enable fb-ed-mailbox.service >/dev/null 2>&1
systemctl restart fb-ed-mailbox.service
sleep 1
systemctl is-active fb-ed-mailbox.service
