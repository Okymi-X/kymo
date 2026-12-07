# Operations guide

Running Kymo for real: the monitor and alerts, deploying on your own server or with Docker, backups, and the private VPN that gives every player their own path to the challenge machines.

[Back to the README](../README.md)

## Monitor: live graphs and attack alerts

**Live tab** (the default). Requests per bucket stacked by outcome (succeeded, refused or not found, rate limited, server error), what people do (sign ins, failed sign ins, new accounts, flag submissions, instances started), players and addresses online, response time, the busiest players and addresses of the last 5 minutes with a trend line, and a week heat map. The range is 15 minutes, 1 hour, 1 day or 1 week, and the view refreshes every 5 seconds. A bucket far above the rest (over three standard deviations above the mean, at least twice the mean and at least 10 requests) is marked as a peak. Click a bar or point to open the Traffic tab on the requests of that moment; red triangles mark alerts and open them.

**Alerts tab.** A check every 30 seconds runs six detectors over the recent request log. Each counts one kind of behaviour per signed in player (or per address when nobody is signed in) inside its own time window:

| Detector | Counts | Alert at | Auto-ban at |
| --- | --- | --- | --- |
| Path scanning | different unknown or missing addresses | 25 in 2 min | 120 |
| Admin probing | refusals on admin routes (a visitor counts each different address once) | 5 in 5 min | 25 |
| Attack strings | requests with `../`, injection or script strings, or probes for `.env` and `.git` | 2 in 5 min | 10 |
| Scanner tool | user agents such as sqlmap, nikto, gobuster, ffuf, nmap | 1 in 5 min | 20 |
| Failed sign ins | failed sign ins from one address | 8 in 5 min | 40 |
| Request flood | all requests | 600 in 1 min | 2000 |

Reaching the alert level raises an alert (high when the ban level was reached, medium for a signed in player below it, low for a visitor). Reaching the ban level bans a **signed in player** automatically, by default for 15 minutes. A detector never bans an address, because it can be a whole network; you can ban it by hand. The rate rules are different: by default 10 rate limited strikes on sign in or registration ban the address for 15 minutes, which also blocks the organizer sign in from it (edit or disable those rules under Rate rules; `GET /health` is never refused). **Many people behind one address** (a venue, a campus, a mobile carrier) are counted apart: each signed in player by account and each browser by a random id the site keeps, and one of them going over a rule is only slowed down. Only the address as a whole, at ten times the rule's limit, can be banned automatically, so a crowd is not banned for being a crowd while a script that invents browser ids still is. Failed sign ins are limited to 5 a minute per browser and 50 per address. **An account** that takes 20 failed sign ins in 15 minutes, from anywhere, is guarded: only browsers that already signed in to it may try it until the failures age out, so guesses spread over many addresses stop while the owner still signs in. The organizer password counts as one account. The list of known browsers is kept in memory: after a restart the counts start over too. When you type an address in the ban form, the Monitor shows how many accounts and browsers used it in the last day, and an alert about an address starts with "shared address: N different browsers" when several were involved: if it is shared, ban the accounts instead. Staff are never counted. Every number is editable under Detection settings (alert level, ban level or never, window, ban length from 5 minutes to permanent), per detector, with a restore button. An alert shows the examples, a per minute chart around it and the requests behind it, and you can ban the player for 5 minutes, 15 minutes, 1 hour, 1 day or permanently, ban the address, or dismiss it with a note. Behaviour you dismissed is not raised again; new behaviour after that is. The Monitor entry in the account menu shows a badge with the open alerts about players.

**Lab hosts tab.** One card per lab host with its fullness, memory, disk and CPU, and a chart of the chosen host over 6 hours to 30 days, with its guard and critical alert as dashed lines and the guard switching on and off and downtime as vertical marks. Lab host alerts (warning, critical, down, back to normal, every host of an event full) go to everyone with the monitor permission and link here; critical and down also show as a banner until they end. Samples are taken every 30 seconds and kept for 48 hours, then as 5 minute averages for 30 days.

**What is stored.** The request log now also keeps the query string (up to 300 characters) and the user agent (up to 200), so the detectors can see attack strings and scanner tools. Request bodies, passwords and session tokens are never stored. Keep secrets out of URLs. Rows are deleted after 7 days.

**Temporary bans of players now end.** A ban with a length used to set the account's banned flag for good; a sweep (every 30 seconds) now ends the ban and lifts the flag when the time is up, unless another ban on the same player still applies.

**API.** `GET /admin/monitor/series?minutes=`, `/hot`, `/heatmap`, `/alerts?status=&who=&page=`, `/alerts/{id}`, `POST /alerts/{id}/dismiss`, `POST /alerts/{id}/ban`, `GET /detectors`, `PUT` and `DELETE /detectors/{kind}`. Reading needs the monitor permission; banning, dismissing and changing detectors need the moderation one. The VPN side (players scanning the lab host from inside the VPN) is not covered yet.

## SIEM: Wazuh, Elastic or any SIEM that reads JSON

The monitor can be read by a SIEM, to see and correlate Kymo's security events next to the rest of your infrastructure. Kymo sends nothing anywhere: the SIEM collects. Every event is one Elastic Common Schema (ECS) document: audit entries (`kymo.audit`, which include instance failures, expiries and stops the lab host could not confirm), bans (`kymo.ban`), detector alerts (`kymo.alert`), requests (`kymo.request`, failed ones by default), the lab host's health samples every 30 seconds (`kymo.lab`: reachable, CPU, memory, disk, instances running and starting, fullness, guard), every flag submission with its verdict but never the submitted value (`kymo.submission`) what each lab host says it did for an instance (`kymo.lablog`: create, inject-failed, remove, reconcile; the platform copies the host's own log over the API it already uses, every few seconds, and keeps it 30 days, so nothing is read from the lab host's disk and the two machines can be on different networks), and a heartbeat for every minute (`kymo.health`: requests, errors, average and slowest response, active players and addresses, and for the latest minute the live instances and lab hosts down). A heartbeat that stops arriving means the platform is down: alert on its absence in your SIEM. Each has a stable `event.id` (`<platform tag>-<table>-<row id>`), so an event read twice is the same event.

Two ways to collect, use either or both:

1. **A JSON lines file** on the Kymo server, read by a Wazuh agent or Filebeat.
   - `KYMO_SIEM_FILE=/var/log/kymo/siem.json` turns it on (the folder must exist and be writable by Kymo; the file is written with mode 0640).
   - `KYMO_SIEM_REQUESTS=off|errors|all` (default `all`) chooses which requests go in. `all` is a lot on a busy event (100 to 150 MB an hour at 100 requests a second); set `errors` to keep only the 4xx and 5xx ones, or `off` for none.
   - `KYMO_SIEM_FILE_MAX_MB` (default 1000; lower it if you set `errors` and the disk is small): past this size the file moves to `siem.json.1` (one old file kept), which both agents follow.
   - The writer keeps its place in the database: after a restart, or a full disk, it carries on where it stopped.
2. **The event feed** `GET /api/v1/siem/events?after=<next>&limit=500&requests=errors`, for a SIEM that polls (Filebeat or Elastic Agent with the httpjson input). Make its token in **Operations > SIEM**: it reads this feed and nothing else, it is shown once, and making a new one revokes the old one. Each page returns `events`, `next` (give it back as `after`) and `more` (true when a full page came back, so ask again at once). Without `after` the feed starts at the oldest event Kymo still keeps (request logs are kept 7 days).

Ready-made settings in `deploy/siem`, tested with Wazuh 4.9 and Elastic 8.15:

- **Wazuh**: `wazuh/ossec-agent.conf` (the `<localfile>` for the agent on the Kymo server) and `wazuh/kymo_rules.xml` (copy to `/var/ossec/etc/rules/` on the manager). Wazuh's own JSON decoder reads the events; the rules (ids 100700 to 100799) raise: lab host unreachable (10, over 2 minutes 13), flag guessing (9), detector alerts (level 10, brute force and attack signatures 12), automatic bans (10), many failed sign ins from one address (10, 8 within 2 minutes), flag sharing (9), account and access changes (8), bans (8), server errors (7), rate limiting (6). They show in the Wazuh dashboard under the `kymo` group.
- **Elastic**: load `elastic/index-template.json` (`PUT _index_template/logs-kymo`), then run Filebeat with `elastic/filebeat-file.yml` (reads the file) or `elastic/filebeat-feed.yml` (polls the feed, from any machine that reaches Kymo). Events land in the `logs-kymo-default` data stream. Import `elastic/kibana-dashboard.ndjson` in Kibana (Stack Management > Saved objects) for the **Kymo monitor** dashboard: alerts, bans and failed sign in counts, events over time, alerts by attack, the addresses behind failures and bans, failed requests by status, staff actions and a log of bans, alerts and flag sharing. `elastic/make_dashboard.py` rebuilds it.

**Operations > SIEM** shows the feed address, the token, where the file is and whether it is written, and the last events as the SIEM receives them. "Write a test event" puts one in the file (Wazuh rule 100706).

## Deploying on your own server

A complete setup is one binary, one SQLite file and, optionally, a container platform for instances. The files in `deploy/` are starting points.

1. **Build.** You need Rust (stable), Node 22 and pnpm. The web interface is embedded in the binary, so build it first:

   ```sh
   cd web && pnpm install --frozen-lockfile && pnpm build && cd ..
   cargo build --release -p kymo-server        # target/release/kymo-server
   ```

   Or build the container image with `docker build -t kymo .` (it does both steps).

2. **Configure.** Copy `deploy/kymo.env.example` to `/etc/kymo/kymo.env` and edit it. At least set `KYMO_ADMIN_PASSWORD`. Keep the file readable only by root and the service user.

3. **Run as a service.** `deploy/kymo.service` is a hardened systemd unit (dedicated user, read-only system, writable state directory only). The install commands are in its header.

4. **Put HTTPS in front.** Run Kymo on `127.0.0.1:8080` and use a reverse proxy: `deploy/Caddyfile.example` (automatic certificates) or `deploy/nginx.conf.example`. Set `KYMO_TRUST_PROXY=1` so rate limits and bans use the real client address, and make sure the proxy does not buffer `text/event-stream` responses (live updates). Without `KYMO_TRUST_PROXY` every player would share the proxy's address and one automatic ban could lock everyone out. Kymo can also serve HTTPS itself, with your certificate or its own for a local domain: see [HTTPS without a proxy](#https-without-a-proxy-and-a-local-domain).

5. **Instances and the VPN (optional).** Add the service user to the `docker` group and uncomment `SupplementaryGroups=docker` in `deploy/kymo.service`, or use Podman as described above. **Membership of the docker group is equivalent to root** on that machine, so run a dedicated server for the event, and do not expose the Docker socket to Kymo in a container on a shared host.

6. **First sign in.** Open `/login` with the organizer password, set the look of the site under *Appearance*, then *Manage events*. Players create their own accounts; you can close sign-ups under *Users*.

7. **Back up.** Set `KYMO_BACKUP_DIR` for scheduled snapshots and copy them off the machine; the *Operations* page also downloads one on demand. To restore, stop the service and run `kymo-server restore backup.db`.

8. **Update.** Take a backup, install the new binary, restart. Database migrations run on start. A backup from an older version restores into a newer binary; the reverse is refused.

**Security checklist before the event:** a long organizer password; HTTPS in front; `KYMO_TRUST_PROXY` matching your proxy; the firewall allows only 443 (and the VPN UDP port or the instance port range if you use them); backups copied off the server and treated as secrets; the container platform socket reachable only by the service user; a test event played end to end with a spare account.

## HTTPS without a proxy, and a local domain

Kymo can serve HTTPS itself. For a domain on the internet, Kymo can get its certificate from Let's Encrypt itself (below), or you can keep Caddy (step 4 above). Built-in HTTPS is for your own certificate, or for an event on a local network that has no public domain.

**Your own certificate.** `KYMO_TLS=files`, `KYMO_TLS_CERT` (the full chain) and `KYMO_TLS_KEY`. The files are read again every hour, so a renewal (certbot, your company's authority) needs no restart. Browsers are told to stay on HTTPS (`Strict-Transport-Security`; `KYMO_TLS_HSTS=0` turns it off).

**A public name with Let's Encrypt.** `KYMO_TLS=acme`, `KYMO_DOMAIN=ctf.example.org`, `KYMO_ADDR=0.0.0.0:443`, `KYMO_HTTP_REDIRECT_ADDR=0.0.0.0:80`, and optionally `KYMO_TLS_ACME_EMAIL` for expiry notices. The name's DNS must point to the server and port 80 must reach it from the internet: the authority checks a file Kymo serves at `/.well-known/acme-challenge/` on the plain HTTP port. The certificate is ordered at start (a temporary one is served for the first seconds), kept in `KYMO_TLS_DIR` with the account key (owner-only), and renewed when a third of its lifetime is left; a failure keeps the current certificate and is tried again an hour later. Try a new setup against Let's Encrypt's staging authority first (`KYMO_TLS_ACME_DIRECTORY=https://acme-staging-v02.api.letsencrypt.org/directory`), whose limits are much higher. HSTS is on.

**A local domain** (`ctf.lan`, a LAN party, a classroom, no internet):

1. Pick the domain and the server's LAN address: `KYMO_TLS=local`, `KYMO_DOMAIN=ctf.lan`, `KYMO_TLS_IPS=192.168.10.5`, `KYMO_ADDR=0.0.0.0:443`, `KYMO_HTTP_REDIRECT_ADDR=0.0.0.0:80`.
2. At the first start Kymo makes a certificate authority in `KYMO_TLS_DIR` (default `tls`, keys owner-only) and a certificate for the domain, every name under it and the listed addresses. It renews that certificate 30 days before its end (it lasts 397 days, the most browsers accept) without a restart. The authority itself lasts 10 years and can only vouch for your domain (a name constraint), so a player who installs it does not trust it for any other site.
3. Players open `http://ctf.lan/ca.crt` (plain HTTP still serves it, everything else redirects) and install it as a trusted authority. The log prints its SHA-256 fingerprint at start: show it on the event screen so players can check what they install. Strict-Transport-Security stays off in this mode, so a player who has not installed it yet can still reach the file; set `KYMO_TLS_HSTS=1` once everyone has.
4. Back up `KYMO_TLS_DIR` with the database: a new authority means every player installs it again.

**Local DNS.** So players can type `ctf.lan` without editing their hosts file, Kymo can answer DNS on the event network: `KYMO_DNS_ADDR=0.0.0.0:53`, `KYMO_DNS_ANSWER=192.168.10.5` (several with `+`), and optional `KYMO_DNS_HOSTS=lab1.ctf.lan=192.168.10.20,...` for other machines. Give the server's address as the DNS server in the network's DHCP settings. The domain and every name under it get `KYMO_DNS_ANSWER`. Other names are asked of `KYMO_DNS_UPSTREAM` (your router, or a public resolver when there is internet), but only for clients on private, loopback or link-local addresses: anyone else gets REFUSED, so the server cannot be used as an open resolver. Without an upstream, other names are refused. It answers over UDP and TCP on the same port, so a client whose answer was too big for UDP asks again over TCP and gets it.

**DNS through the player VPN.** For players who join from outside the event network, set `KYMO_VPN_DNS` to the address of that DNS server as the VPN gateway reaches it (and `KYMO_VPN_DNS_DOMAIN`, default `KYMO_DOMAIN`). Profiles then route that one address through the tunnel and ask it about the event's domain only (split DNS, `DOMAIN-ROUTE`, OpenVPN 2.6 clients and newer): every other lookup keeps using the player's own resolver. The gateway firewall lets players reach that address on port 53 only. Players reconnect to get the new option.

Ports under 1024 need `CAP_NET_BIND_SERVICE`: `deploy/kymo.service` grants it, and nothing else. In Docker, use high ports inside the container and map them (see `compose.yaml`): HTTPS on 8443, and the redirect on 8080 so the image's healthcheck still answers.

HTTP/2 is used when the browser offers it, so many open tabs with live updates do not run out of the browser's six connections per site.

## Run with Docker

```sh
KYMO_ADMIN_PASSWORD='at least 12 characters' docker compose up --build
```

The app serves the interface and the API on port 8080. Data lives in the `kymo-data` volume. The image checks its own health every 30 seconds (`GET /health`, which answers 503 when the database refuses reads or writes, for example a full disk or a read only file), so `docker compose ps` shows `healthy` or `unhealthy` and the `unless-stopped` restart policy can be paired with a watcher if you want automatic restarts. This image is for tournaments and plain events; challenge instances and the VPN need the container platform's socket and host paths, so run the binary on the host for those (see above).

## Backup and restore

`GET /api/v1/admin/ops/backup/download` (organizer) returns a consistent snapshot of the whole database. To restore, stop the server and run `kymo-server restore backup.db`; the current database is kept as `<name>.pre-restore-<time>`. A running server holds a lock on `<name>.lock`, and `restore` refuses while it is held. The restored file is made readable by its owner only. Scheduled and manual backups are written under a hidden `.partial` name and renamed when complete, so a backup cut off by a stop or a full disk is never listed; leftovers are removed at the next start. A single Jeopardy event can be exported and imported as a bundle with `GET /api/v1/admin/events/{id}/export` and `POST /api/v1/admin/events/import`.

## Private VPN for every player

By default an instance gets a port on the server, and anyone who can reach the server can reach it. In **VPN mode** an event's instances live on private networks instead:

```
 player's laptop                         your server
 +--------------+    UDP 1194     +---------------------------+
 | OpenVPN      |  ============>  | gateway container         |
 | (own profile)|                 |  one tunnel address each  |
 +--------------+                 |  firewall: default deny   |
                                  +--+-----------+-----------+
                                     | allowed   | not allowed
                              +------v----+  +---v-------+
                              | lab of    |  | lab of    |
                              | player A  |  | player B  |   no route out,
                              | (private) |  | (private) |   no route between labs
                              +-----------+  +-----------+
```

- Every player (or team, in team events) gets an **isolated lab network** with no route to the internet and no route to other labs. Their instances start inside it at a private address, with nothing published on the host. A machine can also start a connection to **its own player's tunnel address** (to download a payload, or to call back to a listener on the player's computer): it is given the route when it starts and reaches no one else. The player's listener sees the connection come from the machine's lab address, and has to listen on the tunnel address or on all addresses, with the computer's own firewall open for that port on the VPN interface.
- Every account gets its **own OpenVPN profile** (one file, certificate and key inside). The gateway gives each profile a fixed tunnel address and a firewall that allows that address to reach **only its own lab**. Players cannot reach each other's tunnels or labs.
- Teammates share the team's lab, each with their own profile. Leaving or being removed from a team closes the lab to that player immediately.
- Downloading a new profile revokes the old one. A ban or the admin's *Revoke* removes the player's access and drops their session. Certificates are also on a revocation list.

### Setting it up

You need a Linux host, a container platform the Kymo server can talk to (rootful Docker, or Podman through its Docker compatible socket), the `/dev/net/tun` device, and one UDP port reachable from your players (default 1194).

1. **Build the gateway image** (a small Alpine image with OpenVPN and iptables; it holds no secrets):

   ```sh
   docker build -t localhost/kymo/vpn-gateway:1 deploy/vpn-gateway     # or: podman build ...
   ```

2. **Turn it on** in the server environment, next to the instance settings:

   ```sh
   KYMO_INSTANCES=docker
   KYMO_VPN=1
   KYMO_VPN_HOST=vpn.example.org      # what players connect to; a DNS name or an IPv4 address
   KYMO_VPN_DIR=/var/lib/kymo/vpn     # an absolute path on the host
   ```

   On first start Kymo creates its own certificate authority, writes the gateway's config and certificates into `KYMO_VPN_DIR`, starts the container `kymo-vpn-gateway`, and logs `vpn ready`. If the gateway cannot start (image missing, platform down) the server still starts, the *Operations* page shows what is wrong, and the maintenance task retries every 10 minutes.

3. **Open the UDP port** in your firewall (`ufw allow 1194/udp`). Only this port needs to be reachable.

4. **Switch an event to VPN mode:** *Manage events*, open the event, **Overview**, **Instance network**, choose *Private VPN*. Do this while no instance is running.

5. **Players** open the event page, follow *Your private network* (install OpenVPN 2.5 or newer, download the profile, connect), then start their instances. The challenge shows the private address, for example `10.77.0.10:8000`.

6. **Check it** on *Operations*: the gateway should say *Running*, with the private networks and players it knows. *Sync the gateway now* repairs any drift. The same page can revoke a player's VPN by user id.

### Things to know

- **Run Kymo on the host** (the systemd unit in `deploy/`), not inside a container, when you use the VPN. The gateway's directory is mounted by the container platform, which resolves the path on the host.
- **Do not run other containers on the networks Kymo creates**, and keep untrusted containers off the host's default network. Isolation between labs relies on them being separate networks; Kymo attaches only the gateway to them. Challenge containers run with no capabilities, no new privileges and CPU, memory and process limits.
- **The certificate authority's private key is stored in the database** (setting `vpn_ca`), so a database backup restores every issued profile. Treat backups as secrets. Losing the database means players download new profiles.
- **Unused labs are removed** 10 minutes after their last instance stops, and as soon as the event ends. They are created again on demand.
- **Several lab hosts:** each host has its own VPN authority, so a profile opens one gateway only, and switching a player's VPN revokes the old profile. `KYMO_VPN_LABS` must lie inside every lab host's `KYMO_LAB_VPN_POOL`.
- **Limits:** by default 2048 private networks (one /27 each, 21 instances per network) and about 65,000 players. Change the ranges with `KYMO_VPN_TUNNEL` and `KYMO_VPN_LABS` before the first start. How many labs a single gateway handles comfortably has not been measured here; each lab adds one network interface to the gateway, so very large events may want several servers.
- **Rootless Podman** is fine for trying it out. The gateway disables OpenVPN's kernel fast path (DCO), which rootless containers cannot use; player profiles do not need to, because players run OpenVPN on their own machines. On rootless Podman, containers on the host's default network can still route to lab addresses, so use rootful Docker or a dedicated host for real events.
- **Verify a setup yourself** with the integration test, which starts a gateway, two labs and two VPN clients and checks reach, isolation and revocation:

  ```sh
  KYMO_TEST_CLI=docker \
  KYMO_TEST_GATEWAY_IMAGE=localhost/kymo/vpn-gateway:1 \
  KYMO_TEST_IMAGE=localhost/kymo-lab/flag-server:1 \
  cargo test -p kymo-vpn --features docker --test gateway -- --nocapture
  ```
