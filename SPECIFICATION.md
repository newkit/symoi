# Symoi – Specification

Version: 0.0.38.
This document describes what Symoi is and must do. How to install and run it
is in [README.md](README.md). The exact request and response types are in
[docs/API.md](docs/API.md). Planned features are in [§ 12 Planning](#12-planning).

---

## 1. Purpose and scope

Symoi monitors and maintains a fleet of servers over SSH and shows their
state in a web UI:

- Linux servers (Debian, Ubuntu, Fedora, RHEL family, SUSE, Proxmox VE,
  Proxmox Backup Server)
- FreeBSD-based firewalls (pfSense, OPNsense)

For every server Symoi answers three questions:
1. Is it healthy (load, memory, disks, IO, network)?
2. What is its state (OS, packages, updates, services, containers, VMs,
   backups, logs)?
3. Does it need attention?

The answer to question 3 is a color (green / yellow / red / grey) plus a list
of issues.

Symoi also runs maintenance on request: updates, cleanup, reboot, and the
upgrade to the next distribution release. With an LLM it can analyze the
collected logs.

**Not in scope:**
- agents on the servers (only SSH + Python 3, as Ansible needs)
- metrics at sub-minute resolution
- chat integrations beyond webhooks (Slack, Teams, … can be fed by the
  webhook channel or ntfy / Gotify)

## 2. Principles

1. **One task kind = one playbook.** Every kind of data collection or
   maintenance is exactly one plain Ansible playbook in `ansible/playbooks/`:
   - It uses modules and standard commands, and parses their output with Jinja.
   - No helper scripts are copied to servers, there are no inline
     interpreters, and no task logic lives in the backend. The only
     exception is the LLM log analysis.
   - Playbooks are transparent, and every task can carry its own edited copy.
2. **Data from servers is untrusted.**
   - It is never templated by Ansible: data passed into a playbook is base64
     JSON decoded inside an expression.
   - Task parameters are validated against a per-kind whitelist.
   - Log content sent to an LLM is marked as untrusted data.
3. **Read-only by default.** Monitoring tasks change nothing. Maintenance
   tasks:
   - run only when explicitly started, after a confirmation in the UI
   - refuse to change anything without root or sudo
   - check before they act (the release upgrade checks only, unless asked)
4. **Every change ships with tests:** unit, playbook, API, frontend unit and
   browser tests.

## 3. Architecture

```
React/TS/Tailwind (Vite) ──/api──▶ Rust (Axum, Tokio, sqlx) ──▶ PostgreSQL
                                     │ scheduler (15 s tick)
                                     │ executor (bounded concurrency)
                                     ▼
                              ansible-playbook ──ssh──▶ servers
```

| Component | Responsibility |
|---|---|
| Frontend | Status dashboard, server views (tabs per capability), servers, groups, tasks, settings, network analysis |
| API (`backend/src/api`) | JSON REST under `/api`, authentication and authorization middleware |
| Scheduler | Starts due periodic tasks; retention cleanup; recovers runs interrupted by a restart |
| Executor | Runs a task on a server (semaphore `MAX_CONCURRENT_RUNS`, one run per task × server at a time), stores results, logs and runs, queues follow-up tasks |
| Runner (`ansible.rs`) | Private temp dir per run (0600 inventory with credentials, `vars.json` with parameters), timeout, kills the whole process group |
| Status (`status.rs`) | Latest data + thresholds + mutes → color + issues |
| Database | Configuration, results (JSON per kind), runs, log files, users, sessions, audit log |

**Deployment modes** (`scripts/run.sh`):
- `dev`: database container, backend and Vite on the host
- `host`: everything on the host, with a private PostgreSQL cluster
- `containers`: database, backend and an nginx frontend, each in a container

All modes are configured by `config.yaml`. A systemd user service starts
Symoi at boot.

## 4. Data model (PostgreSQL, migrations in `backend/migrations`)

| Table | Content |
|---|---|
| `servers` | name, host name, port, user, auth method (password / key), password, SSH key, sudo (become) + become password, enabled, capabilities |
| `ssh_keys` | name, type, public key, fingerprint, private key file |
| `server_groups`, `server_group_members` | groups of servers (n:m) |
| `tasks` | name, kind, parameters (JSON), interval, periodic, enabled, targets (all servers / groups / servers / excluded servers), own playbook text |
| `task_runs` | task, server, kind, status (running / success / failed), unreachable, error, output (truncated to 64 KiB), start, end, duration, `triggered_by` (user; NULL = scheduler) |
| `results` | server, task, run, kind, data (JSON, normalized to the kind's type), time |
| `log_files` | transferred log files (content, flags) per server and run |
| `settings` | general settings and LLM settings (JSON) |
| `mutes` | server (or all), category, subject (one entry or the whole category), until |
| `net_analysis_prefs` | per server: interface, tool, capture filter |
| `users`, `sessions`, `audit_log` | accounts, login sessions, security-relevant events (§ 9) |
| `notification_channels`, `notification_state`, `notification_log` | notification channels incl. secrets, the issues each channel last reported per server, delivery attempts (§ 8) |

Results, runs, logs and notification log entries older than `retention_days`
are deleted (the latest result per kind is always kept).

## 5. Servers, capabilities and task targets

- **Capabilities** describe what a server offers. They are detected by the
  *OS information* task, or set by hand / with *Probe capabilities* in the
  server dialog:
  - OS: `linux` or `freebsd` / `openbsd` / `netbsd` + `bsd`
  - software: `proxmox`, `pbs`, `pfsense`, `opnsense`, `apache`, `nginx`,
    `docker`, `podman`, `libvirt`, `lvm`, `lxc`

  Every OS information run replaces the stored capabilities.
- **Requirements:** every task kind declares what it needs (`requires`):
  - any server
  - `linux`
  - a specific capability

  Unsupported tasks are skipped by the scheduler, refused with a clear error
  when started explicitly, and their tabs are hidden.
- **Task targets:** all servers (also future ones), selected groups, and/or
  selected servers, minus excluded servers. Nothing selected = the task runs
  nowhere. The task dialog and the server's *Tasks* tab edit the same
  selection.
- **Seeding:** on first start, one task per kind is created.
  - Monitoring tasks are periodic. Packages, updates, OS info and logs run
    every 3600 s; the others use the default rate (600 s).
  - Maintenance and analyze tasks are manual.

## 6. Task kinds

Every kind has:
- a group (monitoring / maintenance / analyze)
- requirements
- documented parameters with defaults and limits
- a typed result

| Group | Kind | Collects / does | Requires |
|---|---|---|---|
| Monitoring | `cpu` | load average / CPU count | any |
| | `memory` | RAM, swap | any |
| | `io_pressure` | PSI io; fallback: iowait, disk utilization | linux |
| | `disk` | usage per filesystem | any |
| | `disk_io` | throughput, IOPS, latency, busy time per disk | linux |
| | `network` | ping a target, optional TCP port | any |
| | `net_io` | interface throughput, packets, errors, drops, link utilization | linux |
| | `os_info` | vendor, version, kernel, uptime, boot id, reboot required, capabilities | any |
| | `packages` | installed packages | any |
| | `updates` | upgradable and auto-removable packages (apt, dnf/dnf5/yum, zypper) | linux |
| | `logs` | log files + journal, last N bytes, classified errors / warnings | any |
| | `containers` | Docker / Podman containers | docker / podman |
| | `libvirt` | VMs, storage pools, networks | libvirt |
| | `lxc` | LXC / LXD / Incus containers | lxc |
| | `lvm` | VGs, PVs, LVs, thin pools, snapshots | lvm |
| | `services` | failed systemd units, required services | linux |
| | `disk_health` | SMART / NVMe, md RAID, ZFS pools | linux |
| | `proxmox` | quorum, nodes, guests, storages, backup jobs, PBS storages | proxmox |
| | `pbs` | datastores (usage, estimated full), GC, verify / sync / prune jobs, backup groups, failed tasks | pbs |
| | `backup_coverage` | every guest in a backup job has a recent backup on a monitored PBS (stored data only, no connection) | proxmox |
| | `pfsense` / `opnsense` | pf state, state table, rules, CARP, gateways, services | pfsense / opnsense |
| | `webserver` | Apache / nginx: running, enabled, config test, ports, vhosts, TLS expiry, logs, usage statistics | apache / nginx |
| Maintenance | `upgrade` | install updates, optional autoremove and reboot if required | linux |
| | `autoremove` | remove unneeded packages | linux |
| | `cleanup` | package cache, journal vacuum, old temp files (dry run possible) | linux |
| | `reboot` | reboot (optionally only if required), wait for it to come back | any |
| | `release_upgrade` | Fedora N → N+1, Debian → next stable, Ubuntu → next release; checks first | linux |
| Analyze | `log_analysis` | LLM verdict on the collected logs (backend-internal) | any |
| – | `custom` | own playbook; any JSON, optional `status` / `message` | any |

The detailed behaviour of each kind (matching rules, thresholds, phases) is
described in README.md and in the header comment of each playbook.

**Rules for maintenance kinds:**
- They need root or sudo and stop before changing anything otherwise.
- After them, the affected data is refreshed:
  - upgrade → updates, packages, OS info
  - reboot → OS info
  - cleanup → disk
  - release upgrade → OS info, updates, packages
- *Release upgrade*:
  - It checks privileges, the target release, free space, held packages and
    every release-dependent repository (HTTP test of the target suite /
    repodata).
  - Any error stops it before a change. Long steps run as async jobs on the
    server. apt sources are backed up and restored on failure.
  - Proxmox and containers are refused.

**Own playbooks** (`backend.custom_playbooks`):
- A task may carry an edited copy of a built-in playbook, or a custom one.
- It is syntax-checked on save. Its result must keep the built-in structure.
- An unchanged copy keeps following the built-in playbook.

## 7. Status evaluation

- **Colors:**
  - **red**:
    - unreachable, or no successful contact for `stale_after_seconds` (1800)
    - a critical threshold exceeded, or another critical issue (missing
      backup, failed verify, degraded LVM, crashed VM, …)
  - **yellow**: a warning threshold exceeded, updates available, log errors,
    a failed last run, or other warnings
  - **green**: no issues
  - **grey**: never contacted, or disabled
- **Default thresholds** (warn / critical), editable in Settings:

  | Metric | Warn | Critical |
  |---|---|---|
  | CPU load per core | 1.0 | 2.0 |
  | Memory % | 85 | 95 |
  | Disk % | 80 | 90 |
  | IO pressure % | 10 | 25 |
  | Disk busy % | 80 | 95 |
  | Link utilization % | 80 | 95 |

- **Issues** have a severity, a category (usually the kind) and an optional
  subject (one filesystem, guest, datastore, …).
- **Mutes** silence an issue per subject, per category, or for the whole
  server, for a chosen duration (default choices 5 min, 1 day, 1 week,
  indefinitely).
- Cluster-wide data (Proxmox) raises issues only on the node the guest runs
  on.

## 8. Further features

- **Network analysis:**
  - On demand, tcpdump or tshark runs on one or more servers.
  - The output is streamed live (SSE) per server, or merged and sorted by
    time.
  - Timestamps are anchored to the controller clock: one offset per capture,
    taken from the first line.
  - Changing the filter, interface or tool of a running capture restarts it.
- **Server groups:** filter the dashboard and run a selection of tasks on
  all members.
- **Run tasks:** on a server or a group, with presets per task group and
  optional per-run parameter overrides.
- **Configuration export / import:** servers, groups, keys, tasks, settings,
  mutes and network preferences as one JSON file.
  - Secrets are included by default.
  - Merge or replace. The import is validated and applied in one transaction,
    with a dry run first.
- **LLM log analysis:**
  - Providers: Anthropic Messages API (default model `claude-opus-5-5`) or
    any OpenAI-compatible endpoint.
  - The API key is never returned. By default only flagged lines are sent.
  - The result is shown in the *Analysis* tab and becomes an issue.
- **Notifications** (0.0.40, `notify.rs`, admins configure them under
  Settings):
  - Channels: email (SMTP: STARTTLS / TLS / none, optional login), webhook
    (JSON POST, optional Authorization header), ntfy (JSON publish, optional
    token), Gotify (application token).
  - Per channel: minimum severity (warning / critical), recovery messages,
    a reminder interval for open issues (5 min – 1 week), quiet hours
    (HH:MM, local time of the Symoi host; may wrap midnight).
  - A notifier loop (30 s) evaluates the status of all enabled servers.
    Muted issues are left out. An issue counts once it was present for
    60 s and stays until it was gone for 60 s (no messages for spikes or
    flapping). After a restart nothing is sent for the first 60 s.
  - Issue identity = category + subject + severity (the message with its
    changing values is not part of it; warning → critical is a new issue).
  - Per channel and server the reported issues are stored: new issues →
    *problem*; none left → *recovery*; unchanged → *reminder* after the
    interval; partly resolved → state update without a message.
  - A failed delivery is logged and retried after 5 minutes. Quiet hours
    hold messages back; what changed is sent afterwards.
  - Saving a channel resets its state: open issues are reported once more
    under the new settings.
  - Secrets (SMTP password, tokens, Authorization header) are never
    returned by the API; a left-out secret keeps the stored value, an empty
    string removes it. Header / address fields reject control characters.
  - Not part of the configuration export (yet).
- **Version display:** the UI shows version and git commit, and warns when
  backend and UI versions differ.

## 9. Security

### 9.1 Accounts, login and roles (0.0.38)

- **Roles:** viewer < operator < admin.

  | Area | viewer | operator | admin |
  |---|:-:|:-:|:-:|
  | Status, servers, results, packages, logs, runs, tasks (read) | ✓ | ✓ | ✓ |
  | Run tasks, groups, "run all" – including maintenance tasks | – | ✓ | ✓ |
  | Mutes | – | ✓ | ✓ |
  | Network analysis (packet capture) | – | ✓ | ✓ |
  | Console / shell (planned) | – | ✓ | ✓ |
  | Change servers, groups, tasks, per-server task assignment, own playbooks | – | – | ✓ |
  | SSH keys, settings changes, LLM settings, config export / import, probe / test connection | – | – | ✓ |
  | Users, audit log | – | – | ✓ |

- **Single permission table:** `auth::access(method, path)` gives the minimum
  access per route: public, login, or role.
  - A unit test parses the router and fails for any route without a
    deliberate level.
  - Unlisted routes require admin.
- **Public:** only `/api/health`, `/api/version` and `/api/auth/login`.
  Everything else needs a session (401 `login_required`). Unknown endpoints
  answer 404.
- **Initial admin:**
  - If no user exists at start, `admin` is created with a random password
    (16 characters from 54, no look-alikes, ~92 bit).
  - It is printed as a banner on stdout (journal, `scripts/run.sh logs`) on
    **every start until it is changed**. For this it is kept in
    `bootstrap_password`, which is cleared at the first change.
- **Forced password change:** the initial password, passwords from user
  creation and admin resets must be changed at the first login. Until then
  every endpoint except `me` / `password` / `logout` answers 403
  `password_change_required`.
- **Passwords:**
  - hashed with argon2id (salted)
  - at least 12 characters, not the user name
  - a change ends the user's other sessions
- **Sessions:**
  - 256-bit random token in the cookie `symoi_session`: `HttpOnly`,
    `SameSite=Strict`, `Path=/`, and `Secure` when
    `backend.cookie_secure` is set or `X-Forwarded-Proto: https`
  - stored server-side as a SHA-256 hash
  - end after 12 h idle, after 7 days at most, at logout, and when the
    user's role or disabled state changes or the password is reset
- **CSRF:** changing requests need a JSON body or the `X-Symoi` header
  (403 `csrf`). Symoi sends no CORS headers.
- **Login backoff:**
  - Counted per user name or client address in a 15-minute window.
  - 5 free failures, then a 15 s wait doubling up to 5 min (429 with
    `Retry-After`).
  - An unknown user name costs the same time as a wrong password.
- **Client address:**
  - Normally the peer address.
  - If the peer is a local or private proxy (Vite, the nginx container), the
    last `X-Forwarded-For` entry is used instead. Earlier entries are ignored
    because the client can forge them.
- **User management (admin):**
  - create (one-time password shown once), change role, enable / disable,
    reset password, delete
  - The last enabled admin cannot be demoted, disabled or deleted. Admins
    cannot disable or delete their own account.
- **Audit log:** login, login failure, logout, password change and reset,
  user created / changed / deleted, and command-line actions – with user,
  address and time.
- **Who ran what:** `task_runs.triggered_by` holds the user who started a run.
- **Command line:**
  - `symoi user list`
  - `symoi user add NAME ROLE`
  - `symoi user reset-password NAME`: recovery; also re-enables the account
  - `symoi user set NAME ROLE`: password from stdin, no forced change; for
    automation and tests

### 9.2 Other security properties

- **Server credentials:**
  - Passwords and private keys are stored in plain text in PostgreSQL.
    Encryption at rest is a possible next step.
  - They are given to Ansible through a 0600 inventory file, never on the
    command line, and never returned by the API.
- **Host key checking** is off by default (`SYMO_HOST_KEY_CHECKING=true`
  enforces it).
- **Own playbooks** allow admins to run any command on the servers and on
  the Symoi host. `custom_playbooks: false` restricts tasks to the built-in
  playbooks.
- **Config export** contains secrets by default (admin only).
- **TLS:** Symoi serves plain HTTP. Use a TLS reverse proxy for access beyond
  the local machine or a trusted network.

## 10. Non-functional requirements

- **Concurrency:**
  - at most `MAX_CONCURRENT_RUNS` (8) playbook runs at a time
  - one run per task × server at a time
  - timeout `RUN_TIMEOUT_SECS` (300 s; upgrade ≥ 1 h)
  - On timeout or shutdown the whole ansible process tree is terminated.
- **Robustness:**
  - Runs interrupted by a restart are marked as failed.
  - Long maintenance steps run as async jobs on the server.
  - The database connection is retried for a minute at start.
- **Compatibility:** old tool versions are supported (column output of lvm,
  fallbacks for PSI, package facts), as are BSD branches for the basic kinds.
- **Network binding:** every service binds to 127.0.0.1 by default.

## 11. Testing

| Suite | Location | What |
|---|---|---|
| Unit (Rust) | `#[cfg(test)]` in each module | status rules, parameter validation, parsing, auth (passwords, tokens, backoff, permission table, CSRF, client address) |
| Playbook | `backend/tests/playbooks.rs` | every playbook run against localhost through the real runner, output validated with the typed structs; stubs in `testenv/stubs/`; native-playbook guard; injection regression test |
| Runner | `backend/tests/runner.rs` | process handling |
| API | `backend/tests/api.rs`, `backend/tests/auth.rs` | CRUD, validation, status flow, login / roles / sessions / users against a throw-away database |
| Frontend unit | `frontend/src/lib/*.test.ts` (vitest) | formatting, status, params, tabs, selection logic |
| Browser | `frontend/e2e/` (Playwright, headless Chromium) | smoke tests against the running app |
| Scripts | `scripts/lib/test_*.py` | config loader, node helper, systemd installer |
| Change tests | `SYMO_TEST_TARGET` | upgrade / autoremove / cleanup / reboot against a disposable SSH container |

---

## 12. Planning

Status per plan:

| Plan | Status |
|---|---|
| [12.1 User accounts, login and roles](#121-user-accounts-login-and-roles) | done (0.0.38) |
| [12.5 Failed systemd services and disk health](#125-failed-systemd-services-and-disk-health) | done (0.0.39) |
| [12.6 Notifications](#126-notifications) | done (0.0.40) |
| [12.2 CVE check with a saved severity filter](#122-cve-check-with-a-saved-severity-filter) | planned |
| [12.3 Console button (ssh / mosh)](#123-console-button-ssh--mosh) | planned – needs 12.1 |
| [12.4 Network devices, LLDP topology (Lenovo, FS)](#124-network-devices-and-lldp-topology) | planned – open questions |

### 12.1 User accounts, login and roles

Specified in § 9.1.

**Decisions:**
- Operators may run every task, including maintenance.
- Operators get console access.
- Viewers see logs; packet capture needs operator.

**Implemented in 0.0.38:**
- backend: auth module, middleware, login / logout / me / password, users,
  audit log, `triggered_by`, the CLI (`scripts/user.sh`), the initial admin
  banner, the config option `cookie_secure`, forwarding headers in nginx and
  Vite
- frontend: login page, forced password change, user menu, return to the
  login when a session ends, buttons by role, Settings → Users / Audit log,
  "By" in the run lists, read-only settings for non-admins
- tests:
  - unit tests (incl. the route coverage)
  - `tests/auth.rs`
  - vitest `lib/auth.test.ts`
  - Playwright `e2e/auth.spec.ts`, with e2e accounts via `scripts/user.sh`
    and cleanup afterwards

### 12.2 CVE check with a saved severity filter

New task kind `vulnerabilities`, one native playbook.

- **Data sources:**
  - **Debian, Ubuntu, Proxmox VE / PBS, Alma, Rocky, RHEL:** OSV.dev
    (`/v1/querybatch`, then `/v1/vulns/{id}`) via the uri module.
    - The requests are made from the Symoi host (`delegate_to: localhost`).
    - This sends the package list to a public service, so it is an opt-in
      setting.
    - `packages.yml` must also collect the source package and version
      (`${source:Package}` / `${source:Version}`), because OSV lists
      Debian / Ubuntu advisories per source package.
  - **Fedora:** `dnf5 -q --assumeno advisory list --security --json` (CVE ids
    from the advisory text); no external service.
  - **FreeBSD / pfSense / OPNsense:** `pkg audit -F --raw=json-compact`.
  - **Gap:** Proxmox's own packages (pve-*, proxmox-*) are in no CVE
    database. They are shown as "not covered".
- **Result per server:** CVE, package, installed version, fixed version,
  severity, summary, link.
  - Severity uses one scale: critical / high / medium / low / unknown.
  - The distribution's rating wins; otherwise the severity is computed from
    the CVSS vector.
- **Saved filter:**
  - minimum severity + "only with an available fix"
  - a global setting, overridable per task, stored in the database
  - controls both the list and the issues: critical / high with a fix →
    critical; others above the threshold → warning
  - set under Settings → Vulnerabilities; the server's vulnerabilities tab
    can change it
- **Tests:**
  - playbook tests with a stub OSV server and stub dnf / pkg
  - unit tests for the severity mapping and status rules
  - API test for the filter
  - vitest
  - Playwright

### 12.3 Console button (ssh / mosh)

Needs 12.1.

- **What:** a *Console* button on every server opens a terminal in the
  browser (xterm.js ↔ WebSocket ↔ backend pty running `ssh` or `mosh`).
  - It is not a task, so the native-playbook rule does not apply.
  - The Vite proxy already forwards WebSockets (`ws: true`).
- **mosh** only when installed on the Symoi host and on the server (the
  packages task shows it); otherwise ssh.
- **Credentials** come from the inventory:
  - SSH key, or the stored password via `sshpass` (never on the command line)
  - host key checking as configured
  - optionally `sudo -i` when become is configured
- **Access:** operator and admin, via `/api/console/...` (already operator in
  the permission table).
- **Audit:** every session goes into the audit log (who, server, address,
  start / end). Idle sessions time out.
- **Tests:**
  - backend test opening a session against the local test target
  - access denied for viewers
  - Playwright test typing `echo` into the console

### 12.4 Network devices and LLDP topology

Goal: monitor switches (and later Wi-Fi access points) next to servers.
Lenovo and FS switches come first. The architecture is open for further
vendors and models.

**Devices instead of servers**
- The sidebar entry *Servers* becomes **Devices**. It lists every device, with
  a type column and filter.
- A device has a `device_type`: `server` (today's servers), `switch`,
  `access_point`, later `firewall`, `router`.
- A device also has a `platform` that selects the driver:
  - `linux` / `bsd`: today's servers
  - `lenovo_cnos`, `lenovo_enos`, `fs_fsos`, …
- The database table and API stay `servers` (no breaking change). New columns
  `device_type` and `platform`; the UI and docs say "device".
- Task kinds declare which device types they apply to. Today's kinds apply to
  `server` only. This matters because network devices have no Python, so
  `os_info` and the other server playbooks must never run on them.
- Status, mutes, groups, task targets and runs work the same for every device
  type.

**Driver architecture (native playbooks, per platform)**
- **Connection:** `ansible.netcommon.network_cli` over SSH, with
  `ansible_network_os` taken from the platform. Commands run on the Symoi
  host; the switch needs no Python.
  - Credentials and the enable password reuse the existing fields: user,
    password or key, and the become password as the enable secret.
- **One include directory per platform:** `ansible/playbooks/includes/net/<platform>/`
  holds:
  - `facts.yml`
  - `ports.yml`
  - `lldp.yml`
  - `lldp_enable.yml`

  Each file runs the vendor's CLI commands and parses them in Jinja (or
  `ansible.utils.cli_parse` with TTP/TextFSM templates in
  `ansible/templates/net/<platform>/`). Each one returns the **normalized
  structure** described below.
- **Generic task playbooks:** `net_info.yml`, `net_ports.yml` and
  `net_topology.yml` include the platform's file
  (`includes/net/{{ symo_platform }}/…`).
  - A new vendor or model = a new include directory + parser templates +
    fixtures. Nothing in the backend changes.
  - A platform without an include fails with "platform X does not support Y".
- **Platforms in scope:**
  - **Lenovo CNOS** (ThinkSystem NE/G8xxx data-center switches):
    `community.network` has `cnos` cliconf/terminal plugins and
    `cnos_command` / `cnos_facts`.
  - **Lenovo ENOS** (older RackSwitch / Flex System): `enos` plugins and
    `enos_command` / `enos_facts`.
  - **FS (FSOS):** the CLI is Cisco-IOS-like. Ansible has no FS plugin, so
    this needs `ansible_network_os` set to a compatible terminal (to be
    tested), or a small cliconf/terminal plugin in `ansible/plugins/`.
    Some FS models run other systems (PicOS, …); these become separate
    platforms.
- **Platform detection:** *Probe capabilities* logs in, reads `show version`
  and sets device type and platform.

**Collected data (normalized, same for every vendor)**

| Kind | Content |
|---|---|
| `net_info` | vendor, model, serial number, firmware / OS version, uptime, management address, CPU / memory, temperature, fans, power supplies, LLDP state |
| `net_ports` | per port: name, description, admin / oper state, speed, duplex, MTU, access / trunk VLANs, PoE (state, watts), error / discard counters (rates between runs), transceiver (type, DOM values if available), err-disabled / STP blocked |
| `net_topology` | LLDP: global state, per port the neighbor (chassis id, system name, port id / description, management addresses, capabilities, system description) |

**Status rules**
- critical:
  - fan or power supply failure
  - temperature critical
  - err-disabled port
  - an uplink that is part of the topology (an LLDP link) going down
- warning:
  - rising error / discard rate
  - half duplex
  - speed below the neighbor's speed
  - LLDP off
  - PoE budget almost used
  - CPU or memory above the thresholds

**Topology discovery**
- Task `net_topology` (manual or periodic), started on one or more **seed
  switches**.
- **Ensure LLDP is on:** if LLDP is off globally or on ports, it is enabled
  through the platform's `lldp_enable.yml`. Every change is listed in the
  result and the audit log.
  - `enable_lldp` (default on, can be switched off for report only)
  - `save_config`: write the running config to the startup config (yes / no –
    open question)
- **Crawl:** for each LLDP neighbor that has a management address and a
  supported platform (recognized from its system description), Symoi tries
  to log in **with the credentials of the device it was found on**. If that
  works, the neighbor's LLDP neighbors are queried in turn.
  - This stays native Ansible: one play per hop, with neighbors added via
    `add_host`.
  - Limits:
    - `max_depth` (default 5)
    - `allowed_networks` (CIDR list; only addresses inside are contacted)
    - a timeout per device
  - Nothing outside the allowed networks is contacted.
- **New devices found:** listed as *discovered* in the result, with platform
  and the credential that worked.
  - Option `auto_add` (default off): add them as devices directly. Otherwise
    Devices → *Discovered* offers one click to add each one.
  - Neighbors that are not supported or could not be logged in to (servers,
    phones, access points, unknown vendors) stay in the graph as **unmanaged
    nodes** with their LLDP information.
- **Servers in the graph:** servers with `lldpd` (`lldpctl -f json`, a small
  server task) report their own side. This links servers to switch ports.
  Otherwise they are matched by the system name or address the switch sees.

**Topology graph**
- New page **Network → Topology** in the sidebar (next to Network
  Analysis).
- **Data:** links come from LLDP in both directions. A ↔ B is one edge,
  labelled with the ports on both sides plus speed. Links seen from only
  one side are dashed.
- **Nodes:** devices colored by status, with a type icon (switch, server,
  AP, unmanaged). Clicking a node opens the device page.
- **Interaction:** zoom and pan, automatic layered layout (elkjs, or
  cytoscape.js with a hierarchical layout). Positions can be dragged and
  are saved. Filter by group, highlight a device's neighbors, search, and
  export as PNG / SVG.
- **API:** `GET /api/topology` returns `{nodes, edges}` built from the
  latest LLDP results of all devices.
- **Access:**
  - viewers see the graph
  - operators run the discovery (it may change the LLDP configuration)
  - admins add discovered devices

**Wi-Fi access points (prepared, later)**
- device type `access_point`
- shown as unmanaged LLDP neighbors until a platform driver exists (e.g.
  UniFi, Aruba Instant On, OpenWrt)
- metrics to add then: clients, radios, channel use

**Console:** the planned console button (12.3) also works for switches (ssh
to the CLI).

**Dependencies:** `ansible.netcommon`, `ansible.utils`, `community.network`
(already installed here), `ansible-pylibssh` or `paramiko`. To be added to
`requirements.txt` / `install-deps.sh`.

**Tests**
- Parser tests per platform with recorded CLI output (fixtures in
  `testenv/net/<platform>/`), run through the real include files with a
  `connection: local` stub.
- A simulated switch for end-to-end playbook tests: an SSH container with a
  fake CLI that answers `show …` from the fixtures, with prompt and enable
  mode, including LLDP neighbors pointing at a second simulated switch to
  test the crawl.
- Unit tests for the status rules and the graph building (dedupe,
  one-sided links); an API test for `/api/topology`.
- vitest for the graph data mapping; Playwright for the topology page and
  the renamed Devices page.

**Open questions**
1. Which models and firmware exactly?
   - Lenovo: CNOS (ThinkSystem NE…) or ENOS (RackSwitch G8xxx / Flex)?
   - FS: which series (S3900, S5850, …) and OS version?
   - Recorded `show version`, `show interface status` and
     `show lldp neighbors detail` outputs, or test access, are needed for the
     parsers.
2. LLDP enabling:
   - Also save the configuration (`write memory`), or the running config
     only?
   - Enable LLDP on all ports or only on uplinks / trunks?
3. Add discovered devices automatically, or only propose them?
4. Is SNMP allowed as an addition (cheaper polling of counters), or CLI
   only?

### 12.5 Failed systemd services and disk health

**Implemented in 0.0.39:** the task kinds `services` (`services.yml`: failed
units, required services, ignore patterns) and `disk_health` (`disk_health.yml`:
smartctl JSON, `/proc/mdstat`, `zpool list`; temperature thresholds as task
parameters), their status rules (§ status in `docs/API.md`), the tabs
"Services" and "Disk health", stubs `testenv/stubs/{systemctl,smartctl,zpool}`
and the mdstat fixture, playbook tests (stub and localhost), the
templating regression test for unit descriptions, unit tests of the status
rules and the parameter validation, vitest `lib/diskHealth.test.ts`.

### 12.6 Notifications

Specified in § 8 (Notifications).

**Implemented in 0.0.40:**
- backend: migration `0011_notifications.sql`, `notify.rs` (channels,
  validation, secret handling, debounce, decisions, messages, delivery via
  reqwest / lettre, notifier loop), `api/notifications.rs` (admin only,
  audit log entries), log retention
- frontend: Settings → Notifications (channels, test button, delivery log)
- tests:
  - unit tests: validation, secrets, quiet hours, debounce, decisions,
    message texts, delivery to local fake HTTP and SMTP servers
  - `tests/notifications.rs`: CRUD, secrets, access, test endpoint, the
    notifier end-to-end (problem, no repeat, quiet hours, recovery, mutes,
    retry after a failure, reset on update)
  - vitest `lib/notifications.test.ts`
  - Playwright `e2e/notifications.spec.ts`
