#!/bin/bash
# The operator's step for a release whose SY.identity reads another schema than the database
# holds (docs/nodes/sy-identity.md, "To empty the database"): stop SY.identity, drop the database
# fluxbee_identity, start SY.identity, which makes it again with the root tenant and the system
# ILKs alone. Runs on the motherbee, as root, right after the release's install:
#   lab/ops.py deploy 0.1.N --snapshot ... --after-install lab/identity-empty-db.sh
# Before it, on the release that still reads the database, what users created is removed through
# the running system: SY.vault's secrets, SY.deploy's records and the users' nodes would name
# tenants and ILKs that no longer exist.
set -u
unit=sy-identity.service
db=fluxbee_identity
pg() { runuser -u postgres -- psql -v ON_ERROR_STOP=1 -At "$@"; }

before=$(pg -c "SELECT count(*) FROM pg_database WHERE datname='$db'")
echo "database $db before: ${before:-?} (1 = there)"
# SY.orchestrator's watchdog starts an inactive system unit again within seconds, and a new
# SY.identity that refuses the database is started again by systemd every 5 s: the unit is masked
# for this boot while the database goes.
systemctl mask --runtime "$unit" >/dev/null 2>&1
systemctl stop "$unit"
pg -c "DROP DATABASE IF EXISTS $db WITH (FORCE)"
rc=$?
systemctl unmask --runtime "$unit" >/dev/null 2>&1
systemctl reset-failed "$unit" >/dev/null 2>&1
systemctl start "$unit"
if [ $rc -ne 0 ]; then
  echo "DROP DATABASE failed ($rc): the database is as it was, SY.identity started again"
  exit 1
fi
for _ in $(seq 1 30); do
  there=$(pg -c "SELECT count(*) FROM pg_database WHERE datname='$db'" 2>/dev/null)
  if [ "$there" = 1 ] && systemctl is-active -q "$unit"; then
    sleep 3
    if systemctl is-active -q "$unit"; then
      echo "database $db made again, $unit active"
      journalctl -u "$unit" --since "-1 min" --no-pager -o cat 2>/dev/null \
        | grep -i "schema\|database" | tail -4
      exit 0
    fi
  fi
  sleep 2
done
echo "$unit did not come up with a new database within 60 s:"
systemctl status "$unit" --no-pager 2>&1 | tail -8
exit 1
