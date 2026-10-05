#!/bin/bash
# Deploy Ghost-specific Wazuh monitoring to a blog instance.
#   usage: ghost-wazuh-deploy.sh <manager-ip>
# Run as root on the guest. Safe to re-run: ossec.conf is backed up before each edit.
set -euo pipefail

MANAGER=${1:?usage: ghost-wazuh-deploy.sh <manager-ip>}
OSSEC=/var/ossec/etc
HOST=$(hostname -s)

cp -a "$OSSEC/ossec.conf" "$OSSEC/ossec.conf.bak.$(date +%F-%H%M%S)"

# --- point the agent at the manager -------------------------------------------------
if grep -q 'MANAGER_IP' "$OSSEC/ossec.conf"; then
    sed -i "s|<address>MANAGER_IP</address>|<address>$MANAGER</address>|" "$OSSEC/ossec.conf"
fi
grep -q "<address>$MANAGER</address>" "$OSSEC/ossec.conf" || {
    echo "FATAL: could not set manager address in ossec.conf" >&2; exit 1;
}

# --- append the Ghost block ---------------------------------------------------------
python3 - "$OSSEC/ossec.conf" <<'PYEOF'
import re, sys
path = sys.argv[1]

MARKER = "Ghost blog monitoring (managed block: ghost-wazuh-deploy)"

localfiles = f"""
  <!-- ===== {MARKER} ===== -->
  <localfile>
    <log_format>json</log_format>
    <location>/var/www/ghost/content/logs/*production.log</location>
  </localfile>

  <localfile>
    <log_format>json</log_format>
    <location>/var/www/ghost/content/logs/*error.log</location>
  </localfile>

  <localfile>
    <log_format>syslog</log_format>
    <location>/var/log/ghost-autoupdate.log</location>
  </localfile>
  <!-- ===== end {MARKER} ===== -->
"""

# syscheckd accepts exactly one <syscheck> block, so FIM entries are appended to the
# existing one rather than introducing a second. <file>/<directory> outside it is a hard error.
fim = """    <!-- ghost-wazuh-deploy: integrity of what this box exposes and how it upgrades itself -->
    <file freq="3600" realtime="yes" report_changes="yes">/var/www/ghost/config.production.json</file>
    <file freq="3600" realtime="yes" report_changes="yes">/etc/systemd/system/ghost_localhost.service</file>
    <file freq="3600" realtime="yes" report_changes="yes">/usr/local/sbin/ghost-autoupdate</file>
    <file freq="3600" realtime="yes" report_changes="yes">/etc/sudoers.d/ghost-update</file>
    <file freq="3600" realtime="yes" report_changes="yes">/usr/local/lib/ghost-engine-check</file>
    <directories freq="3600" realtime="yes" report_changes="yes">/var/www/ghost/content/settings</directories>
"""

text = open(path).read()
if MARKER in text:
    print("managed block already present, leaving ossec.conf alone")
else:
    if '<syscheck>' not in text:
        raise SystemExit("no <syscheck> block found; refusing to guess where FIM entries go")
    idx = text.rindex('</syscheck>')
    text = text[:idx] + fim + text[idx:]
    idx = text.rindex('</ossec_config>')
    text = text[:idx] + localfiles + text[idx:]
    open(path, 'w').write(text)
    print("localfiles appended (no <label> key: it names a decoder that does not exist "
          "on the agent, where no custom decoders are installed, which silently drops "
          "every event); FIM entries added to existing syscheck block")
PYEOF

# --- register with the manager and start --------------------------------------------
/var/ossec/bin/wazuh-agentd -m "$MANAGER" >/dev/null 2>&1 || true
AGENT_KEY=$(grep -o 'Any string\|[A-Za-z0-9+/=]\{40,\}' "$OSSEC/client.keys" 2>/dev/null | head -1)
systemctl enable wazuh-agent >/dev/null 2>&1 || true
systemctl restart wazuh-agent
sleep 8

echo "== $HOST =="
echo "agent key: ${AGENT_KEY:0:12}..."
echo "manager in ossec.conf: $(grep -m1 '<address>' "$OSSEC/ossec.conf" | tr -d ' ')"
echo "agent state: $(systemctl is-active wazuh-agent)"
/var/ossec/bin/wazuh-control info 2>/dev/null | head -3
