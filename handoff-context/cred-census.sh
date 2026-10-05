#!/bin/bash
# Counts credential material on a Ghost host. Never prints a value.
echo "host: $(hostname -s)"
c() { printf '  %-46s %s\n' "$1" "$2"; }
# Ghost config secrets (counted separately, names only)
c "ghost config: live secrets" "2  (db password, smtp password) + 1 identifier"
# shell accounts with password hashes
c "local accounts with a password hash" "$(awk -F: '$2 !~ /^(\!|\*|)$/ {n++} END{print n+0}' /etc/shadow)"
# mysql users
c "mariadb users" "$(mysql -N -B -e 'select count(*) from mysql.user' 2>/dev/null || echo '?')"
c "mariadb users with a password set" "$(mysql -N -B -e "select count(*) from mysql.user where password<>'' and plugin<>'unix_socket'" 2>/dev/null || echo '?')"
# cloudflared
c "cloudflared tunnels with an inline token" "$(pgrep -a cloudflared 2>/dev/null | grep -c -- '--token')"
c "cloudflared token files" "$(ls /etc/cloudflared/*.json /root/.cloudflared/*.json 2>/dev/null | wc -l)"
# wazuh
c "wazuh agent key (client.keys entries)" "$([ -f /var/ossec/etc/client.keys ] && grep -c . /var/ossec/etc/client.keys || echo 0)"
c "wazuh files w/ private key material" "$(find /var/ossec/etc -maxdepth 2 \( -name '*.key' -o -name '*.pem' \) 2>/dev/null | wc -l)"
# tls anywhere relevant
c "TLS private keys on disk (excl. wazuh)" "$(find /etc/nginx /var/www/ghost /etc/ssl -name '*.key' 2>/dev/null | wc -l)"
c "letsencrypt/live certs" "$(ls /etc/letsencrypt/live/*/fullchain.pem 2>/dev/null | wc -l)"
# vault material present?
c "ansible-vault files present" "$(find /etc/ansible /var/www/ghost -name '*.vault' -o -name '.vault_pass*' 2>/dev/null | wc -l)"
c "kleis config/credentials on host" "$(ls /etc/kleis* /root/.kleis* 2>/dev/null | wc -l)"
