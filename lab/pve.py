#!/usr/bin/env python3
"""pve — Proxmox VE API CLI for driving Fluxbee test VMs.

No external deps (stdlib only), real JSON parsing, and — the big one — it drives
commands *inside* VMs through the qemu-guest-agent (`exec`/`push`/`pull`), which
runs as ROOT. That means install the .deb, run fluxbee-firstboot and verify a
hive entirely through the single Proxmox API endpoint: no SSH, no expect, no
sudo, no per-VM tunnel.

Auth / config via env:
  PVE_HOST      (req)  Proxmox host/IP, e.g. 192.168.4.165  (or 127.0.0.1 if tunneled)
  PVE_TOKEN     (req)  API token: 'user@realm!tokenid=secret'
  PVE_NODE             node name (auto-detected if a single node)
  PVE_PORT             default 8006
  PVE_TEMPLATE         clone source VMID, default 9000
  PVE_STORAGE          default local-lvm
  PVE_POOL             default dev
  PVE_BRIDGE           default vmbr0
  PVE_VERIFY_TLS       default 0 (Proxmox ships a self-signed cert)

Examples:
  pve.py nodes
  pve.py list
  pve.py create 201 fb-mb --start            # clone template, start
  pve.py wait-agent 201
  pve.py exec 201 -- 'apt-get install -y /tmp/fluxbee.deb'
  pve.py exec 201 -- 'fluxbee-firstboot'
  pve.py exec 201 -- 'curl -s localhost:8080/hives'
  pve.py push 201 ./packaging/fluxbee-firstboot /usr/local/bin/x
  pve.py snapshots 201                        # oldest first, with dates
  pve.py snapshot 201 clean-install           # refuses a 2nd (rule: one per VM)
  pve.py delsnapshot 201 <the old one>        # irreversible: always on purpose
  pve.py rollback 201 clean-install
  pve.py move-disk 201 scsi0 local-lvm        # VM stopped; the old disk stays as unusedN
  pve.py move-cloudinit 201 local-lvm         # VM stopped; the drive is made again there
  pve.py ip 201
  pve.py destroy 201
"""
import os, re, sys, ssl, json, time, base64, argparse
import urllib.request, urllib.parse, urllib.error

PORT     = os.environ.get("PVE_PORT", "8006")
HOST     = os.environ.get("PVE_HOST", "")
TOKEN    = os.environ.get("PVE_TOKEN", "")
NODE_ENV = os.environ.get("PVE_NODE", "")
TEMPLATE = os.environ.get("PVE_TEMPLATE", "9000")
STORAGE  = os.environ.get("PVE_STORAGE", "local-lvm")
POOL     = os.environ.get("PVE_POOL", "dev")
BRIDGE   = os.environ.get("PVE_BRIDGE", "vmbr0")
VERIFY   = os.environ.get("PVE_VERIFY_TLS", "0").lower() not in ("0", "false", "no", "")

_ctx = ssl.create_default_context()
if not VERIFY:
    _ctx.check_hostname = False
    _ctx.verify_mode = ssl.CERT_NONE


def _need_env():
    miss = [k for k, v in (("PVE_HOST", HOST), ("PVE_TOKEN", TOKEN)) if not v]
    if miss:
        sys.exit("missing env: " + ", ".join(miss) +
                 "\nexport PVE_HOST=... PVE_TOKEN='user@realm!tokenid=secret'")


# pveproxy sometimes closes a connection without answering (2026-09-25, polling exec-status and
# tasks/status: http.client.RemoteDisconnected, a ConnectionResetError). A GET is idempotent, so it
# is retried. Anything else may already have been APPLIED (a DELETE of a snapshot did), so it fails
# loud and the caller looks at the state before trying again.
_GET_RETRIES = 3


def api(method, path, data=None, timeout=30, quiet_errors=False):
    """One API call. Returns parsed 'data', or raises SystemExit with the body."""
    _need_env()
    url = "https://%s:%s/api2/json%s" % (HOST, PORT, path)
    body, headers = None, {"Authorization": "PVEAPIToken=%s" % TOKEN}
    if data is not None:
        body = urllib.parse.urlencode(data, doseq=True).encode()
        headers["Content-Type"] = "application/x-www-form-urlencoded"
    attempts = 1 + (_GET_RETRIES if method == "GET" else 0)
    for attempt in range(attempts):
        req = urllib.request.Request(url, data=body, headers=headers, method=method)
        try:
            with urllib.request.urlopen(req, context=_ctx, timeout=timeout) as r:
                return json.loads(r.read().decode()).get("data")
        except urllib.error.HTTPError as e:
            if quiet_errors:
                raise
            sys.exit("API %s %s -> HTTP %s: %s" % (method, path, e.code, e.read().decode("utf-8", "replace")))
        except (ConnectionResetError, ssl.SSLEOFError, urllib.error.URLError) as e:
            # A TLS EOF is pveproxy closing the connection as well (0.1.139's gate, 2026-11-13: "[SSL:
            # UNEXPECTED_EOF_WHILE_READING]" on a GET exec-status, inside a URLError): a GET is retried.
            dropped_types = (ConnectionResetError, ssl.SSLEOFError)
            dropped = isinstance(e, dropped_types) or isinstance(getattr(e, "reason", None), dropped_types)
            if dropped and attempt + 1 < attempts:
                time.sleep(1 + attempt)
                continue
            if quiet_errors:
                raise
            if dropped:
                sys.exit("API %s %s -> connection dropped without a response (%s). %s" % (
                    method, path, e, "Gave up after %d retries." % _GET_RETRIES if method == "GET"
                    else "It may have been APPLIED: check the state before retrying."))
            sys.exit("API %s %s -> connection error: %s\n"
                     "Is %s:%s reachable from here? If Proxmox is on a LAN this sandbox "
                     "cannot reach, tunnel it from your machine:\n"
                     "  ssh -N -L %s:%s:%s <jump-host>\n"
                     "then set PVE_HOST=127.0.0.1." % (method, path, e.reason, HOST, PORT, PORT, HOST, PORT))


_VM_NODES = {}


def node(vmid=None):
    """The node to ask. With `vmid`, the node that machine is on now, read from the cluster (a
    cluster's machines are on more than one node, and a migration moves them); a machine the
    cluster does not list yet (a create) falls to PVE_NODE. Without, PVE_NODE or the single node."""
    if vmid is not None:
        key = str(vmid)
        if key not in _VM_NODES:
            _VM_NODES.clear()
            for r in api("GET", "/cluster/resources?type=vm") or []:
                if r.get("type") == "qemu" and r.get("node"):
                    _VM_NODES[str(r.get("vmid"))] = r["node"]
        if key in _VM_NODES:
            return _VM_NODES[key]
    if NODE_ENV:
        return NODE_ENV
    nodes = api("GET", "/nodes") or []
    if len(nodes) == 1:
        return nodes[0]["node"]
    names = ", ".join(n["node"] for n in nodes)
    sys.exit("multiple nodes (%s) — set PVE_NODE" % names)


def forget_vm_node(vmid):
    """After a migration: the next call reads where the machine is again."""
    _VM_NODES.pop(str(vmid), None)


def wait_task(upid, timeout=600):
    if not upid:
        return
    # A task runs on the node written in its UPID ("UPID:<node>:..."), which is not always
    # PVE_NODE: a migration runs on the SOURCE node. Ask that node, and don't demand PVE_NODE.
    parts = upid.split(":")
    n = parts[1] if len(parts) > 2 and parts[0] == "UPID" and parts[1] else node()
    t0 = time.time()
    sys.stderr.write("  task %s\n" % upid)
    while True:
        st = api("GET", "/nodes/%s/tasks/%s/status" % (n, urllib.parse.quote(upid, safe="")))
        if st.get("status") == "stopped":
            ex = st.get("exitstatus")
            if ex == "OK":
                return
            sys.exit("  task failed: %s" % ex)
        if time.time() - t0 > timeout:
            # Only this wait ends: the task itself is NOT stopped and may still be running on its
            # server (VM 110's disk move, 2026-12-29). Read its state before anything else.
            sys.exit("  task timeout after %ss: the wait ended, the task was not stopped and may still run" % timeout)
        time.sleep(2)


# ---------------- commands ----------------

def cmd_nodes(a):
    for n in api("GET", "/nodes") or []:
        print("%-12s %-8s cpu=%.0f%% mem=%s/%s" % (
            n["node"], n.get("status", "?"), 100 * n.get("cpu", 0),
            n.get("mem", "?"), n.get("maxmem", "?")))


def cmd_list(a):
    vms = [r for r in api("GET", "/cluster/resources?type=vm") or [] if r.get("type") == "qemu"]
    for v in sorted(vms, key=lambda x: x["vmid"]):
        print("%-6s %-22s %-8s %-12s %s" % (
            v["vmid"], v.get("name", ""), v.get("status", "?"), v.get("node", ""),
            "template" if v.get("template") else ""))


def cmd_status(a):
    n = node(a.id)
    st = api("GET", "/nodes/%s/qemu/%s/status/current" % (n, a.id))
    for k in ("name", "status", "qmpstatus", "uptime", "maxmem", "cpus", "ha"):
        if k in st:
            print("%-10s %s" % (k, st[k]))
    if (st.get("agent") in (1, "1")) or a.id:
        print("agent      %s" % st.get("agent", "?"))
    # The VM's lock and where each of its disks is, from its configuration (a read). The
    # status above never says a lock: a failed snapshot task leaves one (FINDINGS B-30),
    # and "no lock" was once reported from a read that could not show it. Only the lock
    # and the disk lines are printed: the configuration also holds cloud-init's secrets.
    cfg = api("GET", "/nodes/%s/qemu/%s/config" % (n, a.id))
    print("lock       %s" % (cfg.get("lock") or "none"))
    _print_disks(cfg)


_DISK_KEY = re.compile(r"^(scsi|virtio|sata|ide|efidisk|tpmstate|unused)\d+$")


def _volume(value):
    """A disk line's volume ("<storage>:<name>"), without its options."""
    return str(value).split(",")[0]


def _size_bytes(value):
    """The `size=` of a disk line in bytes, or None when the line has none."""
    m = re.search(r"(?:^|,)size=(\d+(?:\.\d+)?)([KMGT]?)", str(value))
    if not m:
        return None
    return int(float(m.group(1)) * {"": 1, "K": 2**10, "M": 2**20, "G": 2**30, "T": 2**40}[m.group(2)])


def _print_disks(cfg):
    # Only the volume and its size: a VM's configuration also holds cloud-init's secrets.
    for k in sorted(cfg):
        if _DISK_KEY.match(k):
            m = re.search(r"(?:^|,)size=([^,]+)", str(cfg[k]))
            print("%-10s %s%s" % (k, _volume(cfg[k]), ("  size=" + m.group(1)) if m else ""))


def cmd_create(a):
    n = node()
    clone = {"newid": a.id, "name": a.name, "full": 1}
    if POOL:
        clone["pool"] = POOL
    if STORAGE:
        clone["storage"] = STORAGE
    print("clone template %s -> VM %s (%s)" % (TEMPLATE, a.id, a.name))
    upid = api("POST", "/nodes/%s/qemu/%s/clone" % (n, TEMPLATE), clone, timeout=60)
    wait_task(upid)
    cfg = {"agent": "enabled=1", "memory": a.mem, "cores": a.cores}
    if a.ip == "dhcp":
        cfg["ipconfig0"] = "ip=dhcp"
    else:
        gw = a.ip.split("/")[0].rsplit(".", 1)[0] + ".1"
        cfg["ipconfig0"] = "ip=%s,gw=%s" % (a.ip, gw)
    if a.sshkey and os.path.exists(os.path.expanduser(a.sshkey)):
        cfg["sshkeys"] = urllib.parse.quote(open(os.path.expanduser(a.sshkey)).read(), safe="")
    if a.ciuser:
        cfg["ciuser"] = a.ciuser
    # FINDINGS B-18: Proxmox's cloud-init upgrades every package at a clone's first boot unless
    # ciupgrade is 0 (Proxmox 8.1+). On a current template that takes about a minute (on a stale
    # one it took 11: rebuild it with lab/template-rebuild.py). --ciupgrade 0 skips it.
    cfg["ciupgrade"] = int(a.ciupgrade)
    api("POST", "/nodes/%s/qemu/%s/config" % (n, a.id), cfg)
    if a.disk:
        try:
            api("PUT", "/nodes/%s/qemu/%s/resize" % (n, a.id),
                {"disk": "scsi0", "size": a.disk}, quiet_errors=True)
        except urllib.error.HTTPError:
            sys.stderr.write("  (resize scsi0 skipped — check disk bus)\n")
    print("  VM %s ready (stopped)" % a.id)
    if a.start:
        cmd_start(a)


# The operator's rule (2026-12-28, FINDINGS B-30): the servers need time between two commands on a
# VM. A start, a snapshot or a snapshot's deletion sent seconds after another command failed three
# times that day (a start 3 s and 10 s after a hard stop; a deletion 33 s after one, which left the
# VM locked). So every command that changes a VM's state or its files ends with a pause: whatever
# is sent next, by a person or a script, comes that much later. A hard stop gets the long one: the
# task ends at once while the server still closes the VM's files.
SETTLE_SECS = int(os.environ.get("PVE_SETTLE_SECS", "30"))
SETTLE_AFTER_HARD_STOP_SECS = int(os.environ.get("PVE_SETTLE_AFTER_HARD_STOP_SECS", "120"))


def settle(secs=None):
    secs = SETTLE_SECS if secs is None else secs
    if secs > 0:
        sys.stderr.write("  settling %ss before the next command\n" % secs)
        time.sleep(secs)


def cmd_start(a):
    n = node(a.id)
    wait_task(api("POST", "/nodes/%s/qemu/%s/status/start" % (n, a.id), {}))
    print("  started %s" % a.id)
    settle()


def cmd_stop(a):
    n = node(a.id)
    hard = getattr(a, "force", False)
    act = "stop" if hard else "shutdown"
    wait_task(api("POST", "/nodes/%s/qemu/%s/status/%s" % (n, a.id, act), {}))
    print("  %s %s" % (act, a.id))
    settle(SETTLE_AFTER_HARD_STOP_SECS if hard else None)


def cmd_reboot(a):
    n = node(a.id)
    wait_task(api("POST", "/nodes/%s/qemu/%s/status/reboot" % (n, a.id), {}))
    print("  rebooted %s" % a.id)
    settle()


def cmd_destroy(a):
    n = node(a.id)
    try:
        api("POST", "/nodes/%s/qemu/%s/status/stop" % (n, a.id), {}, quiet_errors=True)
    except urllib.error.HTTPError:
        pass
    settle(SETTLE_AFTER_HARD_STOP_SECS)
    upid = api("DELETE", "/nodes/%s/qemu/%s?purge=1&destroy-unreferenced-disks=1" % (n, a.id))
    wait_task(upid)
    print("  destroyed %s" % a.id)
    settle()


# Operator rule (2026-09-25, lowered from 3 to 1 on 2026-10-29): one snapshot per VM, the backup.
# On LVM-thin each snapshot keeps every block the VM has changed since it was taken, in the pool
# that ALL the VMs share (fb-mb had 14, one per release: deleting 11 freed 19 GiB; the pool reached
# 94% in FINDINGS B-17). So `snapshot` refuses a 2nd. Deleting the old one is irreversible, so it
# stays an explicit step (`delsnapshot`), never a side effect of creating.
MAX_SNAPSHOTS = 1


def _snapshots_by_age(n, vmid):
    snaps = [s for s in (api("GET", "/nodes/%s/qemu/%s/snapshot" % (n, vmid)) or [])
             if s.get("name") != "current"]
    return sorted(snaps, key=lambda s: s.get("snaptime", 0))


def cmd_snapshot(a):
    n = node(a.id)
    have = _snapshots_by_age(n, a.id)
    if len(have) >= MAX_SNAPSHOTS:
        sys.exit("  vm%s already has %d snapshots (rule: max %d). Delete the oldest first, on purpose:\n"
                 "    pve.py delsnapshot %s %s"
                 % (a.id, len(have), MAX_SNAPSHOTS, a.id, have[0]["name"]))
    name = a.name or ("snap-%d" % int(time.time()))
    upid = api("POST", "/nodes/%s/qemu/%s/snapshot" % (n, a.id),
               {"snapname": name, "vmstate": 1 if a.vmstate else 0})
    wait_task(upid)
    print("  snapshot %s of %s" % (name, a.id))
    settle()


def cmd_delsnapshot(a):
    n = node(a.id)
    wait_task(api("DELETE", "/nodes/%s/qemu/%s/snapshot/%s" % (n, a.id, a.name)))
    print("  deleted snapshot %s of %s" % (a.name, a.id))
    settle()


def cmd_rollback(a):
    n = node(a.id)
    upid = api("POST", "/nodes/%s/qemu/%s/snapshot/%s/rollback" % (n, a.id, a.name), {})
    wait_task(upid)
    print("  rolled back %s -> %s" % (a.id, a.name))
    settle()


# Moving a VM's disks to another storage (FINDINGS B-30: the hive VMs' system disks leave the
# NAS for the server's own `local-lvm`). Rules, the operator's and the lab's:
#   - the VM is STOPPED and holds no lock and no snapshot (a snapshot's section in the
#     configuration names the old disk; one per VM is deleted first, on purpose);
#   - the source is NEVER deleted by the move (no `delete`): Proxmox keeps the old volume in the
#     configuration as `unusedN`, and it is removed on purpose only after the VM was seen
#     working on the new disk;
#   - one call and the pause, like every other command here: the servers need time.
def _refuse_unless_movable(n, vmid):
    st = api("GET", "/nodes/%s/qemu/%s/status/current" % (n, vmid))
    if st.get("status") != "stopped":
        sys.exit("  vm%s is %s: its disks are moved with the VM stopped (pve.py stop %s)"
                 % (vmid, st.get("status"), vmid))
    cfg = api("GET", "/nodes/%s/qemu/%s/config" % (n, vmid))
    if cfg.get("lock"):
        sys.exit("  vm%s is locked (%s): nothing is moved over a lock" % (vmid, cfg["lock"]))
    have = _snapshots_by_age(n, vmid)
    if have:
        sys.exit("  vm%s holds the snapshot %s, whose section names the old disk. Delete it first, "
                 "on purpose:\n    pve.py delsnapshot %s %s" % (vmid, have[0]["name"], vmid, have[0]["name"]))
    return cfg


def _is_cloudinit(value):
    return "cloudinit" in _volume(value)


def cmd_move_disk(a):
    n = node(a.id)
    cfg = _refuse_unless_movable(n, a.id)
    if a.disk not in cfg or not _DISK_KEY.match(a.disk) or a.disk.startswith("unused"):
        sys.exit("  vm%s has no disk %s" % (a.id, a.disk))
    if _is_cloudinit(cfg[a.disk]):
        sys.exit("  %s is vm%s's cloud-init drive: pve.py move-cloudinit %s %s" % (a.disk, a.id, a.id, a.storage))
    cur = _volume(cfg[a.disk])
    if cur.startswith(a.storage + ":"):
        print("  vm%s %s is already on %s (%s)" % (a.id, a.disk, a.storage, cur))
        return
    size = _size_bytes(cfg[a.disk])
    room = api("GET", "/nodes/%s/storage/%s/status" % (n, a.storage))
    if not room.get("active") or "images" not in str(room.get("content", "")):
        sys.exit("  storage %s on %s is not active or holds no VM disks" % (a.storage, n))
    if size is None or room.get("avail", 0) < size:
        sys.exit("  storage %s on %s has %s bytes free and %s needs %s" % (a.storage, n, room.get("avail"), a.disk, size))
    t0 = time.time()
    upid = api("POST", "/nodes/%s/qemu/%s/move_disk" % (n, a.id), {"disk": a.disk, "storage": a.storage})
    wait_task(upid, timeout=a.timeout)
    print("  moved vm%s %s: %s -> %s in %.0f s; the old disk stays, as unused" % (a.id, a.disk, cur, a.storage, time.time() - t0))
    _print_disks(api("GET", "/nodes/%s/qemu/%s/config" % (n, a.id)))
    settle()


def cmd_move_cloudinit(a):
    # A cloud-init drive holds nothing of its own: Proxmox writes it from the VM's cloud-init
    # settings at every start. So it is not copied: the drive is removed and made again on the
    # other storage, and no cloud-init setting is touched.
    n = node(a.id)
    cfg = _refuse_unless_movable(n, a.id)
    keys = [k for k in cfg if re.match(r"^(scsi|virtio|sata|ide)\d+$", k) and _is_cloudinit(cfg[k])]
    if len(keys) != 1:
        sys.exit("  vm%s has %d cloud-init drives; this command moves exactly one" % (a.id, len(keys)))
    key, cur = keys[0], _volume(cfg[keys[0]])
    if cur.startswith(a.storage + ":"):
        print("  vm%s's cloud-init drive is already on %s (%s)" % (a.id, a.storage, cur))
        return
    wait_task(api("POST", "/nodes/%s/qemu/%s/config" % (n, a.id), {"delete": key}))
    print("  removed vm%s's cloud-init drive %s (%s)" % (a.id, key, cur))
    settle()
    wait_task(api("POST", "/nodes/%s/qemu/%s/config" % (n, a.id), {key: "%s:cloudinit" % a.storage}))
    print("  made vm%s's cloud-init drive %s again on %s" % (a.id, key, a.storage))
    _print_disks(api("GET", "/nodes/%s/qemu/%s/config" % (n, a.id)))
    settle()


def cmd_snapshots(a):
    n = node(a.id)
    for s in _snapshots_by_age(n, a.id):
        print("%s  %-34s %s" % (time.strftime("%Y-%m-%d %H:%M", time.localtime(s.get("snaptime", 0))),
                                s.get("name", ""), s.get("description", "")))


def cmd_ip(a):
    n = node(a.id)
    try:
        r = api("GET", "/nodes/%s/qemu/%s/agent/network-get-interfaces" % (n, a.id), quiet_errors=True)
    except urllib.error.HTTPError:
        sys.exit("  agent not responding yet (boot + qemu-guest-agent needed) — try wait-agent")
    for iface in (r or {}).get("result", []):
        for ad in iface.get("ip-addresses", []) or []:
            ip = ad.get("ip-address", "")
            if ad.get("ip-address-type") == "ipv4" and not ip.startswith("127."):
                print(ip)


def cmd_wait_agent(a):
    n, t0 = node(a.id), time.time()
    while True:
        try:
            api("POST", "/nodes/%s/qemu/%s/agent/ping" % (n, a.id), {}, timeout=8, quiet_errors=True)
            print("  agent up on %s" % a.id)
            return
        except (urllib.error.HTTPError, urllib.error.URLError, ConnectionResetError, TimeoutError):
            pass
        if time.time() - t0 > a.timeout:
            sys.exit("  agent did not come up within %ss" % a.timeout)
        time.sleep(3)


# Proxmox's Perl API writes the guest-exec arguments to the agent channel without encoding
# characters above U+00FF: a single one (an em-dash in a comment, a "→" in an echo) leaves the
# QEMU guest agent WEDGED — every later call, even guest-ping, times out ("QEMU guest agent is
# not running") until the agent restarts. Proven A/B on VM110, 2026-09-25: "é" (Latin-1) passes,
# "—" (U+2014) wedges it. This was the real cause of the "qga flaky under load" episodes. So
# non-ASCII argv never travels raw: each arg is base64-encoded (pure ASCII) and decoded back in
# the guest by a tiny ASCII-only bootstrap that execs the ORIGINAL argv exactly (the `.`
# sentinel keeps trailing newlines that `$(...)` would strip). ASCII argv is sent unchanged.
_EXEC_B64_BOOTSTRAP = (
    'a=(); for b in "$@"; do x="$(printf %s "$b" | base64 -d; printf .)"; a+=("${x%.}"); done; '
    'exec "${a[@]}"'
)


def _ascii_safe_argv(argv):
    if all(arg.isascii() for arg in argv):
        return argv
    encoded = [base64.b64encode(arg.encode("utf-8")).decode("ascii") for arg in argv]
    return ["/bin/bash", "-c", _EXEC_B64_BOOTSTRAP, "pve-exec"] + encoded


def _undo_latin1_mojibake(s):
    """Proxmox hands back the guest's UTF-8 output bytes as Latin-1 characters ("—" arrives as
    "â€”", "é" as "Ã©"). Round-trip them; leave text alone if it was not such a mis-decode."""
    try:
        return s.encode("latin-1").decode("utf-8")
    except (UnicodeEncodeError, UnicodeDecodeError):
        return s


def _agent_exec(n, vmid, argv, input_data=None):
    """Run argv (list) in the VM via guest agent (as root). Returns (exitcode, out, err)."""
    data = {"command": _ascii_safe_argv(argv)}
    if input_data is not None:
        data["input-data"] = input_data
    started = api("POST", "/nodes/%s/qemu/%s/agent/exec" % (n, vmid), data)
    pid = started.get("pid")
    while True:
        st = api("GET", "/nodes/%s/qemu/%s/agent/exec-status?pid=%s" % (n, vmid, pid))
        if st.get("exited"):
            return (st.get("exitcode", 0),
                    _undo_latin1_mojibake(st.get("out-data", "")),
                    _undo_latin1_mojibake(st.get("err-data", "")))
        time.sleep(1)


def cmd_exec(a):
    n = node(a.id)
    # everything after `--` is the command; wrap in bash -lc unless --raw. The guest agent runs
    # without HOME (FINDINGS B-7): /root/.profile then sources "/.cargo/env" and every command
    # carries that error on stderr (it broke pollers). Set HOME explicitly, as B-7 prescribes.
    cmdline = " ".join(a.cmd)
    argv = a.cmd if a.raw else ["/usr/bin/env", "HOME=/root", "/bin/bash", "-lc", cmdline]
    code, out, err = _agent_exec(n, a.id, argv, a.input)
    if out:
        sys.stdout.write(out if out.endswith("\n") else out + "\n")
    if err:
        sys.stderr.write(err if err.endswith("\n") else err + "\n")
    sys.exit(code or 0)


def cmd_push(a):
    """Write a local file into the VM via agent file-write (small files only).

    The QEMU guest agent takes base64. We base64-encode the RAW BYTES here and
    pass `encode=0` ("content is already encoded"). Letting Proxmox encode it
    (`encode=1`) breaks on any non-Latin-1 character: its Perl `encode_base64`
    dies with "Wide character in subroutine entry" (hit pushing a script whose
    comments contain an em-dash). Encoding the bytes ourselves also makes binary
    files work, and never double-encodes (Proxmox only encodes when encode=1).
    """
    n = node(a.id)
    raw = open(a.local, "rb").read()
    if len(raw) > 900_000:
        sys.exit("  file too big for agent file-write (%d bytes). Serve it over HTTP "
                 "and `exec <id> -- curl -o %s <url>` instead." % (len(raw), a.remote))
    content = base64.b64encode(raw).decode("ascii")
    api("POST", "/nodes/%s/qemu/%s/agent/file-write" % (n, a.id),
        {"file": a.remote, "content": content, "encode": 0})
    print("  wrote %s (%d bytes) -> %s:%s" % (a.local, len(raw), a.id, a.remote))


def cmd_pull(a):
    n = node(a.id)
    r = api("GET", "/nodes/%s/qemu/%s/agent/file-read?file=%s" % (n, a.id, urllib.parse.quote(a.remote)))
    content = r.get("content", "")
    if r.get("truncated"):
        sys.stderr.write("  (truncated by agent)\n")
    if a.local:
        open(a.local, "w").write(content)
        print("  read %s:%s -> %s" % (a.id, a.remote, a.local))
    else:
        sys.stdout.write(content)


def main():
    p = argparse.ArgumentParser(prog="pve", description="Proxmox VE API CLI for Fluxbee test VMs")
    sub = p.add_subparsers(dest="cmd", required=True)

    sub.add_parser("nodes").set_defaults(fn=cmd_nodes)
    sub.add_parser("list").set_defaults(fn=cmd_list)

    s = sub.add_parser("create"); s.add_argument("id"); s.add_argument("name")
    s.add_argument("--ip", default="dhcp"); s.add_argument("--mem", default="4096")
    s.add_argument("--cores", default="2"); s.add_argument("--disk", default="20G")
    s.add_argument("--sshkey", default="~/.ssh/id_rsa.pub"); s.add_argument("--ciuser", default="fluxbee")
    s.add_argument("--ciupgrade", default="1", choices=("0", "1"),
                   help="cloud-init's package upgrade at the first boot (default 1, Proxmox's; 0 skips it)")
    s.add_argument("--start", action="store_true"); s.set_defaults(fn=cmd_create)

    for name, fn in (("start", cmd_start), ("reboot", cmd_reboot), ("status", cmd_status)):
        s = sub.add_parser(name); s.add_argument("id"); s.set_defaults(fn=fn)

    s = sub.add_parser("stop"); s.add_argument("id"); s.add_argument("--force", action="store_true"); s.set_defaults(fn=cmd_stop)
    s = sub.add_parser("destroy"); s.add_argument("id"); s.set_defaults(fn=cmd_destroy)

    s = sub.add_parser("snapshot"); s.add_argument("id"); s.add_argument("name", nargs="?")
    s.add_argument("--vmstate", action="store_true"); s.set_defaults(fn=cmd_snapshot)
    s = sub.add_parser("delsnapshot"); s.add_argument("id"); s.add_argument("name"); s.set_defaults(fn=cmd_delsnapshot)
    s = sub.add_parser("rollback"); s.add_argument("id"); s.add_argument("name"); s.set_defaults(fn=cmd_rollback)
    s = sub.add_parser("snapshots"); s.add_argument("id"); s.set_defaults(fn=cmd_snapshots)
    s = sub.add_parser("move-disk"); s.add_argument("id"); s.add_argument("disk"); s.add_argument("storage")
    s.add_argument("--timeout", type=int, default=3600); s.set_defaults(fn=cmd_move_disk)
    s = sub.add_parser("move-cloudinit"); s.add_argument("id"); s.add_argument("storage"); s.set_defaults(fn=cmd_move_cloudinit)

    s = sub.add_parser("ip"); s.add_argument("id"); s.set_defaults(fn=cmd_ip)
    s = sub.add_parser("wait-agent"); s.add_argument("id"); s.add_argument("--timeout", type=int, default=180); s.set_defaults(fn=cmd_wait_agent)

    s = sub.add_parser("exec"); s.add_argument("id")
    s.add_argument("--raw", action="store_true", help="don't wrap in bash -lc")
    s.add_argument("--input", default=None, help="stdin for the command")
    s.add_argument("cmd", nargs=argparse.REMAINDER); s.set_defaults(fn=cmd_exec)

    s = sub.add_parser("push"); s.add_argument("id"); s.add_argument("local"); s.add_argument("remote"); s.set_defaults(fn=cmd_push)
    s = sub.add_parser("pull"); s.add_argument("id"); s.add_argument("remote"); s.add_argument("local", nargs="?"); s.set_defaults(fn=cmd_pull)

    a = p.parse_args()
    if getattr(a, "cmd", None) == "exec" and a.cmd and a.cmd[0] == "--":
        a.cmd = a.cmd[1:]
    a.fn(a)


if __name__ == "__main__":
    main()
