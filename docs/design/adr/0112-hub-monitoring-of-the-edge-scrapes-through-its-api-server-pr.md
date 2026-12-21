# 0112. Hub monitoring of the edge: scrapes through its API server, probes and alerts

- Status: Proposed (2026-12-21)
- Decision questions: Q1 to Q4 (end of the Context), on whether monitoring must be in place before the cut-over, the path from the hub to the edge's metrics ports and whether backend2's endpoint is scraped, where alerts are sent, and the starting thresholds. Until the maintainer answers, it stays Proposed ([ADR 0001](0001-record-architecture-decisions.md) §6), and no manifest depends on it. It is the design that [ADR 0023](0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §9 plans and its follow-up 5 asks for, and it keeps the two properties that §9 sets. It amends §9 in one point only if the maintainer accepts Q2's proposal for backend2: §9 names backend2's endpoint among those for the hub to scrape, and this ADR leaves it out (§2).

## Context

### What there is to read

| Fact | Source |
|---|---|
| backend3 serves the OpenMetrics text format at `/metrics` on its second port, `metrics` (9464). No Route targets that port, so it is never public. The port serves `GET /metrics` and nothing else. "Only the hub's monitoring may reach the port, by a path that its own ADR designs." | ADR 0023 §9; `AGENTS.md`, "Metrics"; `src/controllers/metrics.rs` |
| The families and labels, as `tests/requests/metrics.rs` snapshots them: `http_server_request_duration_seconds` (`_bucket`, `_count`, `_sum`; labels `method`, `route`, `status`), `db_client_connections{state}`, `loco_queue_jobs{state}`, `loco_queue_oldest_queued_job_age_seconds`, `backend3_login_failures_total`, `backend3_login_locks_total{target}`, `backend3_login_throttled_total`, `backend3_rich_text_normalized_total{rule}`, `backend3_rich_text_read_resanitized_total{entity}`, `backend3_rich_text_sanitize_failed_total{reason}`, `backend3_log_lines_dropped_total`, `media_uploads_total{outcome}`, `media_upload_bytes_total{stage}`, `media_image_optimisation_seconds`, `process_cpu_seconds_total` and `process_resident_memory_bytes`. A rename or another port is the maintainer's decision, because the alerts below are built on these names. | `tests/requests/metrics.rs`; `AGENTS.md`, "Metrics"; research: DECISIONS R15 (D85), R43 (D195) |
| `route` is the route template or `unmatched`, never the request path. `status` 499 means that the client, or the router at its timeout, closed the connection before backend3 answered. The latency buckets run from 5 ms to 120 s, the longest request that the admin API's Route lets through. | `src/domain/http_metrics.rs` |
| The series of the sign-in families, both lock targets included, of the queue states, of the upload outcomes and of the two rich-text read families exist at 0 from the first scrape, so a first increase after a restart is seen. | `tests/requests/metrics.rs`; `src/controllers/metrics/logins.rs`, `src/controllers/metrics/uploads.rs` |
| The scrape-time families (the pool's `db_client_connections`, the queue's `loco_queue_jobs` and `loco_queue_oldest_queued_job_age_seconds`, and `process_*`) are left out of a scrape whose source cannot be read, which never fails the scrape: "a missing family means 'could not be read'". The scrape itself stays up. | `AGENTS.md`, "Metrics"; `src/controllers/metrics/runtime.rs` |
| An upload that would leave less than `media.min_free_bytes` free on the uploads volume is refused and counted as `media_uploads_total{outcome="no_space"}`. | [ADR 0015](0015-media-separate-static-server-media-library-image-optimisatio.md) §3, §6; `src/controllers/metrics/uploads.rs` |
| The media Service has a `metrics` port (9113, an nginx exporter sidecar that reads nginx's `stub_status` on the pod's loopback), and the PostgreSQL Service has one (9187, postgres_exporter v0.20.1). No Route targets them. PostgreSQL's volume is 2 GiB. | website_k8s@f727496:verseghy-website/media/, verseghy-website/postgres/; research: DECISIONS R9 (D33, D34), R23 (D116) |
| "Nothing that scrapes, stores or ships runs on the edge": "no Prometheus, Grafana, Loki, OpenTelemetry collector or log agent". | ADR 0023 §9; research: DECISIONS 36 |
| The edge is one single-node MicroShift 4.20 (Kubernetes 1.33) with 4 CPUs and about 7.3 GiB of memory, as the hub's ACM reported it. Its free storage is still unknown. backend3 runs one replica. | design overview, Open questions (the edge node's row); research: SYNTHESIS §8.2 (O13); website_k8s@f727496:verseghy-website/backend3/deployment.yaml |
| The hub is reachable only on the LAN. Its Argo CD already reaches the edge's MicroShift API server, `api.microshift.verseghy-gimnazium.net`, to deploy, and its ACM manages the edge. Staging runs on the hub. | ADR 0023, "Platform" and §9; ADR 0014; design overview, Open questions (the edge node's row); research: DECISIONS 42 |
| The research described the hub as OKD 4, and ADR 0023 asks for its product and version from its release image before a monitoring design relies on them. The private runbooks' session records hold a read of the hub's release payload, `ocp-release`, as OpenShift Container Platform 5.0.1 on 2026-11-15, the version 5.0.3 on 2026-12-07, and the hub's ACM as 2.17.5 on 2026-12-08. Nobody read either again for this ADR. | ADR 0023, "Platform"; the private runbooks' session records |

Where a name and the release payload disagree, the payload wins, so this ADR follows the private record over the research's OKD 4. It was written against the OpenShift Container Platform 5.0 monitoring documentation, the MicroShift 4.20 documentation and the ACM 2.17 documentation, the recorded minor version. The confirmation that ADR 0023 asks for therefore rests on that record, not on a read for this design. The follow-up's first step reads the hub's release image and the ACM version again; if either differs, the follow-up checks this design against that version's documentation before it writes a manifest.

### What the hub's monitoring offers (OpenShift Container Platform 5.0)

| Fact | Source |
|---|---|
| Monitoring for user-defined projects is enabled with `enableUserWorkload: true` in the `cluster-monitoring-config` ConfigMap, a cluster-admin change. Its Prometheus, one for the whole cluster and shared by every user-defined project, keeps 24 hours of data by default; `retention` and `retentionSize` in `user-workload-monitoring-config` change that for all of them. | CMO configuration reference; "Modify retention time and size" |
| A ServiceMonitor in a user-defined project finds Services only in its own namespace. An endpoint authenticates with `authorization.credentials` from a Secret, `basicAuth` or `oauth2`; `bearerTokenFile` is rejected. The scrape interval may lie between 5 seconds and 5 minutes. | "Specify how a service is monitored"; "Example service endpoint authentication settings"; "Set scrape intervals, evaluation intervals, and enforced limits" |
| Not supported: the Prometheus Operator's `Probe` resource ("symptom based monitoring"), custom Prometheus instances, monitoring objects in `openshift-*` or `kube-*` projects, and changes to the monitoring namespaces' own objects other than the Alertmanager secret. | "Monitoring support considerations" |
| Alerts of user-defined projects go to the platform Alertmanager, or to a dedicated one for user-defined projects (`alertmanager.enabled` in `user-workload-monitoring-config`). With routing for user-defined projects enabled (`alertmanagerMain.enableUserAlertmanagerConfig`, or `enableAlertmanagerConfig` on the dedicated one), an `AlertmanagerConfig` in a project routes that project's alerts, and only those, to its receivers. | "Understand alert routing for user-defined projects"; "Configure alert routing for user-defined projects"; CMO configuration reference |

### The ways in, and what each costs the edge

| Way | What it adds on the edge | Network path | Fits ADR 0023 §9 |
|---|---|---|---|
| A. The hub's Prometheus scrapes through the edge API server's service proxy, `/api/v1/namespaces/verseghy/services/<name>:metrics/proxy/metrics`, with the token of a ServiceAccount whose grant names only those three ports | One ServiceAccount, Role, RoleBinding and token Secret. No pod. The API server forwards three small requests a minute. | Hub to the edge API server, the path Argo CD already uses | Yes |
| B. The same API path through ACM's cluster-proxy add-on, whose agent on the edge opens a tunnel to the hub | The add-on's agent pods, unless they already run there, plus the objects of A | Edge to the hub's cluster-proxy entrypoint, which the edge must reach, as ACM's agent there already reaches the hub | Yes |
| C. ACM Observability | A Prometheus on the edge to federate from, and an S3-compatible object store and several volumes on the hub | Edge to hub | No: a scraping stack on the edge |
| D. A remote-write or OTLP agent on the edge (Prometheus in agent mode, MicroShift's optional OpenTelemetry collector RPM) | An always-running agent | Edge to an endpoint on the hub | No: an agent that ships |
| E. A push from the edge (a CronJob that pushes to a Pushgateway) | A pod start every minute | Edge to an endpoint on the hub | No: it scrapes and ships from the edge |
| F. A Route or a port open to the hub alone (authentication or an address allow-list) | A routed listener for the metrics ports | Hub to the edge router | No: it routes the metrics ports, which §9 forbids, on a new listener guarded only by a secret or an address list |
| G. A tunnel of its own (WireGuard or SSH between hub and edge, or `oc port-forward`) | A host daemon, or a long stream per target that breaks with each pod restart; port-forward needs `pods/portforward`, raw TCP to the pod | Either way | Only the daemon variant, at the cost of a new network path to run |

Sources: "Monitoring support considerations" (5.0); Red Hat Advanced Cluster Management 2.17, observability and the cluster-proxy add-on; Red Hat build of MicroShift 4.20, the `microshift-observability` collector.

The slice asks the maintainer:

- **Q1, before the cut-over.** "Must monitoring be in place before the cut-over? (a) All of it: scrapes, probes, alerts and a receiver, as a precondition of the cut-over; (b) the probes of the public URLs, their alerts and a working receiver before the flip, and the edge scrapes and their alerts within 7 days of the go decision; (c) none of it: monitoring follows the cut-over, with no date. Proposed: (b)." The read-only parallel run has no fixed end, so (b) sets a bound of its own; §6 names what goes unalerted until the edge scrapes run.
- **Q2, the path.** "How does the hub read the edge's metrics ports? (A) The hub's Prometheus scrapes through the edge API server's service proxy, with a token whose grant names only the three metrics ports; (B) the same, through ACM's cluster-proxy tunnel, which needs the hub's cluster-proxy entrypoint reachable from the edge. Proposed: (A). And backend2's endpoint, which ADR 0023 §9 also names: (i) left out of the scrapes and read by hand while backend2 runs; (ii) scraped through the same path, with a grant on backend2's one Service port, which reaches its API too. Proposed: (i)."
- **Q3, where alerts go.** "(a) The platform Alertmanager, with this project's routing in an `AlertmanagerConfig` beside the rules, to one receiver that the maintainer names, kept in a Secret: a webhook, or an e-mail address, which also needs an SMTP relay, a sender address and the relay's credentials; (b) the same through a dedicated Alertmanager for user-defined projects; (c) the hub console only, no notification. Proposed: (a)."
- **Q4, the thresholds.** "Start with the thresholds of §4 and 15 days of retention, which applies to every user-defined project on the hub, and tune them after the first month of production data?"

## Decision

### 1. The path: the edge API server's service proxy (Q2)

The hub's monitoring for user-defined projects scrapes the three metrics ports through the edge MicroShift API server's service proxy:

- **The URL.** `https://<edge API server>/api/v1/namespaces/verseghy/services/<service>:metrics/proxy/metrics` for `backend3`, `media` and `postgres`, where `metrics` is the port's name in each edge Service. The API server forwards the GET to the Service's endpoints in plain HTTP. Nothing is routed, and no pod is added on the edge.
- **The edge side.** In the edge namespace `verseghy`: a ServiceAccount (proposed name `hub-metrics-reader`), a Role that allows only `get` on `services/proxy` for those three Services and their `metrics` ports, a RoleBinding, and a token Secret for the ServiceAccount.
- **What the token reaches.** RBAC cannot restrict a path: a `get` on `services/proxy` for a Service's `metrics` port covers every path and query behind `/proxy/` on that port. Beyond what every authenticated account may do, the token therefore reaches whatever the three ports serve, not only `/metrics`. backend3's port serves `GET /metrics` alone. postgres_exporter also serves `/probe`, which connects to a database that the request names (its multi-target mode), so a holder of the token could make the exporter open connections to any address that the edge's pod network reaches. The follow-up checks every endpoint that each exporter version serves; where one cannot be turned off, it limits what the pod can reach (for example with an egress NetworkPolicy on the postgres pod), or records the accepted risk with the maintainer.
- **The hub side.** In one hub project for this monitoring (proposed name `verseghy-monitoring`): a Secret with the token, delivered through the External Secrets Operator from 1Password like every other credential (ADR 0023 §11); the CA that the hub's Argo CD already trusts for the edge API server; one scrape target per edge Service, labelled `job="backend3"`, `job="media"` and `job="postgres"`, each with the path above, `scheme: https`, the CA and the server name for TLS, and `authorization` from the Secret. A ServiceMonitor reaches only Services in its own project, so each target is a Service there without a selector, whose EndpointSlice holds the edge API server's IP address, so the TLS server name carries the API server's host name. If the live version cannot scrape an address outside the cluster that way, or writing that EndpointSlice needs a cluster-scoped grant, the follow-up uses a small relay on the hub instead; either way, nothing changes on the edge.
- **The interval.** 60 seconds, with a 10-second timeout. The API server forwards three requests a minute, and each may add one line to its audit log.
- **One project.** The scrapes, the probes (§3), the rules (§4) and the routing (§5) live in the same hub project, because a project's rules read that project's series and its routing applies to its own rules only.
- **The token is a credential.** It joins the rotation inventory, and the rotation step at the cut-over renews it with the others ([ADR 0023](0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §11; [cutover.md](../cutover.md) §11).

Way B is the fallback if the maintainer prefers that the edge open the connection, or if the direct path stops working. It reads the same URL behind the add-on's prefix with the same token. Its agent on the edge connects to the hub's cluster-proxy entrypoint, so that entrypoint must be reachable from the edge, through whatever path ACM's agent there already uses to reach the hub. It also depends on ACM's add-ons on a MicroShift managed cluster, which the follow-up would confirm first.

### 2. What is scraped

- The three dedicated metrics ports that ADR 0023 §9 provides: backend3's `/metrics`, the media server's exporter and PostgreSQL's exporter.
- backend2's endpoint, which §9 also names, is left out (proposed, Q2). backend2 has no metrics port of its own, so a `services/proxy` grant for it would let the token call backend2's API as well, and backend2 retires with the read-only parallel run ([ADR 0026](0026-backend2-unchanged-and-running-until-decommissioning.md)). Its `query_req_count` is read by hand, as ADR 0023 §7 reads it at short intervals for the SSR measurement, and [cutover.md](../cutover.md) §13 item 5 takes it as an input to the decommissioning decision.
- Staging on the hub is scraped in-cluster by a ServiceMonitor in its own project, with no edge path. The follow-up tries the rules there first, without a receiver.
- The hub's Prometheus for user-defined projects keeps 15 days with a persistent volume (Q4), instead of the default 24 hours, so a weekly pattern can be seen. It is one instance for the whole hub, so its retention and its volume apply to every user-defined project there.

### 3. Probes of the public URLs

The `Probe` resource is not supported in OpenShift Container Platform 5.0, so a blackbox exporter runs as a small Deployment in the hub project and a ServiceMonitor scrapes it, one endpoint per target, with the target and the module as parameters. Without more, the four endpoints would give the same target labels and their series would collide, so each endpoint relabels `instance` from its `target` parameter (`__param_target`). Every 60 seconds, with a 10-second timeout, it sends a GET over TLS and expects a 2xx answer and a valid certificate:

| Target | Why |
|---|---|
| `https://verseghy-gimnazium.net/` | The public site. |
| `https://backend3.microshift.verseghy-gimnazium.net/_readiness` | backend3 with its database and queue ([ADR 0016](0016-no-redis-in-memory-cache-postgres-queue-cronjob-tasks.md)); `503` on failure. |
| `https://backend3.microshift.verseghy-gimnazium.net/admin/` | The admin's entry page, which shows the sign-in. |
| One small file under `https://verseghy-gimnazium.net/storage/` | The media server; the follow-up picks a file that is known to stay. |

The probes measure the site from the hub's network, as a reader on the internet sees it. They also give `probe_ssl_earliest_cert_expiry` for each host.

### 4. Alerts (Q4)

Every rule below is a proposal, in one PrometheusRule in the hub project. `critical` means the site or a part of it is down; `warning` means an operator should look within the day.

| Alert | Expression (proposal) | For | Severity | What the operator does |
|---|---|---|---|---|
| A public URL is down | `probe_success == 0` | 3m | critical | Check the edge, the router and the pod; the `instance` label names the URL (§3). |
| A certificate expires soon | `probe_ssl_earliest_cert_expiry - time() < 14 * 86400` (critical below 3 days) | 1h | warning | Renew the certificate. |
| An edge metrics port cannot be read | `up == 0`, for each of the three edge jobs | 10m | warning | If all three fail, the path is broken (token, API server, network); if one, that pod or exporter is. |
| backend3 cannot read a source of its own | `absent(loco_queue_jobs{job="backend3"}) and on() (up{job="backend3"} == 1)`, and the same for `db_client_connections` and `process_resident_memory_bytes` | 10m | warning | backend3 answers its scrape but leaves out the families of a source that it cannot read (`AGENTS.md`, "Metrics"), so the rules on the queue, the pool or the process are silent meanwhile. Read the log; the queue read has a statement timeout. |
| backend3 answers with server errors | `sum(rate(http_server_request_duration_seconds_count{job="backend3",status=~"5.."}[10m])) / sum(rate(http_server_request_duration_seconds_count{job="backend3",status!="499"}[10m])) > 0.05`, while that rate of all requests is above 0.02 a second | 10m | critical | Read the logs with `oc logs`; `503 server_busy` means the sanitiser or the hash permits are saturated. |
| A route is slow | `histogram_quantile(0.95, sum by (route, le) (rate(http_server_request_duration_seconds_bucket{job="backend3",method="GET"}[15m]))) > 2.5`, for a route with more than one GET a minute | 15m | warning | Find the route and its cause. Only reads count: an upload's optimisation may take up to 120 s ([ADR 0015](0015-media-separate-static-server-media-library-image-optimisatio.md)), a save of a body waits up to `settings.rich_text.wait_secs` for the sanitiser ([editor.md](../editor.md) §7.7), and a sign-in waits for its hashes. A read of a body whose tag does not verify waits for the same permits (editor.md §8.2), so a burst of those shows here. |
| The job queue is stuck | `loco_queue_oldest_queued_job_age_seconds > 900` | 5m | warning | The worker in the backend3 process is stopped or behind; jobs are not latency-critical ([ADR 0016](0016-no-redis-in-memory-cache-postgres-queue-cronjob-tasks.md) §3). |
| A job failed | `delta(loco_queue_jobs{job="backend3",state="failed"}[30m]) > 0` | 0m | warning | Failed jobs stay failed; read the log, then `jobs retry` or clean up. |
| A client address is locked | `increase(backend3_login_locks_total{target="address"}[15m]) > 0` | 0m | warning | One address filled its window of failed sign-ins (by default 20 in 15 minutes, [ADR 0023](0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §3). If it is the school's address, editors there wait for the window. |
| Many accounts are locked | `increase(backend3_login_locks_total{target="account"}[1h]) > 10` | 0m | warning | Password guessing across accounts; read the activity log. |
| Many failed sign-ins | `increase(backend3_login_failures_total[1h]) > 100` | 0m | warning | As above. |
| Many throttled sign-ins | `increase(backend3_login_throttled_total[15m]) > 50` | 0m | warning | As above. |
| Stored bodies need re-tagging | `increase(backend3_rich_text_read_resanitized_total[15m]) > 0` | 0m | warning | Run `content_normalize` ([ADR 0013](0013-rich-text-editor-and-html-sanitiser.md), follow-up 6; [editor.md](../editor.md) §8.3). |
| A stored body was refused | `increase(backend3_rich_text_sanitize_failed_total[15m]) > 0` | 0m | warning | The body is served empty; the log line once per row names the row and the reason ([ADR 0108](0108-sanitised-copies-of-unverified-rich-text-bodies-cached-in-me.md) §4). |
| Log lines were dropped | `increase(backend3_log_lines_dropped_total[15m]) > 0` | 0m | warning | `oc logs` misses lines; find what floods the log. |
| The database pool is saturated | `max_over_time(db_client_connections{job="backend3",state="idle"}[15m]) == 0` | 0m | warning | Every pooled connection was busy for 15 minutes; check slow queries and the pool size. |
| The uploads volume is full | `increase(media_uploads_total{job="backend3",outcome="no_space"}[1h]) > 0` | 0m | warning | An upload was refused because it would have left less than `media.min_free_bytes` free ([ADR 0015](0015-media-separate-static-server-media-library-image-optimisatio.md) §6); free space or grow the volume. |
| The database nears its volume's size | `sum(pg_database_size_bytes{job="postgres"}) > 0.8 * 2 * 1024^3` | 30m | warning | The databases take more than 80% of PostgreSQL's 2 GiB volume, which the write-ahead log shares; grow the volume. The follow-up takes the size from the volume's manifest when it writes the rule. |
| An exporter lost its server | `pg_up == 0` or `nginx_up == 0` | 5m | warning | The exporter answers but cannot read PostgreSQL or nginx. |

Notes on the table:

- **Any increase.** ADR 0013's follow-up 6, which names the family from before its `backend3_` prefix (research: DECISIONS R43 (D195)), and editor.md §8.3 ask for an alert on any non-zero value of the rich-text read fallback. A counter stays non-zero until the pod restarts, so an alert on its value would keep firing after `content_normalize` has fixed the rows; the rules fire on any increase instead, as ADR 0108 reads it. Every other threshold is a starting value to be tuned on production data.
- **The exporters' names.** `pg_up`, `pg_database_size_bytes` and `nginx_up` are the names of the exporters' documentation; the follow-up checks them against the exporter versions on the edge.
- **The edge's disk.** The node's own disk is not read, because nothing scrapes the node itself, and its free storage is still unknown. The two volume rules watch the two volumes that fill with the site's data.
- **No memory alert.** backend3's memory rises far above its request during an image optimisation, by design (website_k8s@f727496:verseghy-website/backend3/deployment.yaml), so a memory alert would fire on ordinary uploads. Memory and CPU stay on the console's graphs.

### 5. Where alerts go (Q3)

Alerts go to the platform Alertmanager. Routing for user-defined projects is enabled on it (`alertmanagerMain.enableUserAlertmanagerConfig: true`), and an `AlertmanagerConfig` in the hub project routes this project's alerts to one receiver that the maintainer names, kept in a Secret that the External Secrets Operator fills, never in Git. A webhook needs its URL, and its token if it takes one. An e-mail receiver also needs an SMTP relay (the smarthost), a sender address and the relay's credentials, delivered the same way; backend3 sends no mail, so this design has no relay of its own. Alerts are grouped by alert name; a `critical` alert repeats every hour and a `warning` every 12 hours while it fires; the warnings of backend3 are held back while its readiness probe fails. Until a receiver exists, the alerts show only in the hub console.

### 6. Before the cut-over (Q1)

Proposed: the probes, their alerts and a working receiver are a precondition of the flip, because they need nothing on the edge. The edge scrapes and their alerts follow within 7 days of the go decision. The read-only parallel run lasts until the maintainer decides to decommission ([cutover.md](../cutover.md) §10; [ADR 0003](0003-cut-over-one-rehearsed-flip-then-a-read-only-parallel-run.md) §7), so it cannot bound them.

From go on, backend3 is the only writable admin. Until the edge scrapes run, nothing alerts on backend3's own families: its server errors and latency, the queue and the pool, the sign-in locks, the rich-text families, on which ADR 0013's follow-up 6 and editor.md §8.3 rely before an operator runs `content_normalize`, dropped log lines and a full uploads or database volume. Only the probes alert then. Meanwhile an operator reads backend3's `/metrics` by hand through the path of §1, with the operator's own access, in phase 8's watch and then once a day. If the maintainer chooses (a) or (b), cutover.md gains the matching precondition, and for (b) the check at the end of the 7 days.

## Consequences

- Positive:
  - Nothing that scrapes, stores or ships runs on the edge, and `/metrics` stays unrouted: both properties of ADR 0023 §9 hold.
  - The edge gains no pod. It serves three proxied requests a minute, on the path that its deployments already depend on.
  - The alerts use the names as the snapshot test holds them, so a rename shows in that test's diff before it can break an alert.
  - Staging tries the scrapes and the rules on the hub before production depends on them.
- Negative:
  - The hub runs monitoring for user-defined projects (its own Prometheus, Thanos Ruler and Prometheus Operator) and a blackbox exporter, and its one Prometheus for user-defined projects keeps 15 days of every such project's data.
  - A new token reaches every path of the three metrics ports through the edge API server, postgres_exporter's `/probe` included (§1). Its grant is narrow, but it is another credential to rotate.
  - backend2's counter is read by hand only (§2).
  - When the edge API server is down, the scrapes fail with it, though the site may still serve; the probes tell the two apart.
  - An outage of the hub's own internet link fails every probe and every scrape at once. The operator checks the hub's link first.
  - When the hub is down, nothing watches the edge, and nothing says so. A check from outside both, which ADR 0023 did not choose (research: QUESTIONS 36 A), would be needed for that.
  - The blackbox exporter is not a Red Hat component; its image is pinned and updated like the platform's other images.
- Follow-up work:
  - A website_k8s pull request, for human review (research: DECISIONS R2), adds the pieces below once the maintainer has answered. Its files describe what they do in their own words.
    1. First, it reads the hub's release image and the ACM version, with read-only commands, and checks this design against that version's documentation if it differs from OpenShift Container Platform 5.0 or ACM 2.17.
    2. On the edge, in `verseghy`: the ServiceAccount, the Role (`get` on `services/proxy` for the three metrics ports only), the RoleBinding and the token Secret of §1.
    3. It checks every endpoint that the two exporter versions serve besides their metrics, postgres_exporter's `/probe` first, and limits what the pod can reach or records the accepted risk with the maintainer (§1).
    4. On the hub, the cluster settings: monitoring for user-defined projects, its 15-day retention and volume for every user-defined project there, and routing for user-defined projects on the platform Alertmanager. They are ConfigMaps in `openshift-monitoring` and `openshift-user-workload-monitoring` that only a cluster administrator changes, so the PR either adds them where the hub's cluster configuration is kept or hands them to the maintainer as a reviewed one-time change. If the hub already enables them, it adds nothing.
    5. It checks who may write the EndpointSlice (or the Endpoints that are mirrored into one) of each selector-less Service in `verseghy-monitoring`. Since Kubernetes 1.22 the aggregated `edit` and `admin` roles no longer write Endpoints or EndpointSlices, so the hub's Argo CD may need a grant for them in that project. The slice holds the edge API server's IP address, and the scrape's TLS server name its host name (§1). If this needs a cluster-scoped grant, the hub relay of §1 replaces the selector-less Services.
    6. On the hub, the project `verseghy-monitoring`, managed by the hub's Argo CD through an Application of its own: the ExternalSecret for the token and the receiver, the edge API server's CA, the targets and ServiceMonitors of §1, the blackbox exporter's Deployment, Service, module configuration and ServiceMonitor with the relabeling of §3, the PrometheusRule of §4 and the AlertmanagerConfig of §5.
    7. In staging's project on the hub: a ServiceMonitor for staging's backend3 and a copy of the rules, without a receiver.
    8. A check that every target is up and every rule loads, on staging first, then against the edge.
  - The private runbook adds the token to the rotation inventory, with its rotation step, and the by-hand read of backend3's `/metrics` of §6 if Q1 is answered (b).
  - If Q1 is answered (a) or (b), cutover.md gains the precondition.
  - After the first month of production data, the thresholds of §4 are tuned in a new proposal if they need to change.
- What must be true in code and tests:
  - No backend3 code changes. `tests/requests/metrics.rs` keeps the snapshot of every name and label that §4 uses, and the series that §4 expects at 0 from the first scrape.
  - A backend3 PR that renames a family or a label, or moves a metrics port, has the maintainer's agreement (`AGENTS.md`, "Metrics") and updates this ADR's §4 and the snapshot of `tests/requests/metrics.rs`. The PrometheusRule lives in website_k8s, so a website_k8s PR changes it before, or together with, the image bump that brings the rename (for a while, a rule may match both names), and no alert loses its series in production.

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| B: the API path through ACM's cluster-proxy tunnel | this slice | Kept as the fallback (§1). It adds the add-on's agent pods on the edge unless they already run, needs the hub's cluster-proxy entrypoint reachable from the edge, and depends on ACM's version and its support of MicroShift, for the same scrape. |
| C: ACM Observability | ACM 2.17 documentation | It federates from a Prometheus on the managed cluster, which ADR 0023 §9 rules out, and needs an object store and volumes on the hub. |
| D: a remote-write or OTLP agent on the edge | MicroShift 4.20 documentation; ADR 0023 §9 | An agent that ships is ruled out on the edge. |
| E: a push from the edge | this slice | It starts a pod every minute on a small node, and it scrapes and ships from the edge. |
| F: a Route for `/metrics` with authentication or an allow-list | ADR 0023 §9 | It routes the metrics ports, which ADR 0023 §9 rules out, on a new listener guarded only by an application secret or an address list. Way A adds no listener and uses the API server's authentication and RBAC, which already guard the deploy path. |
| G: a tunnel of its own | this slice | A host daemon on the edge and a new network path to run; `oc port-forward` grants raw TCP to the pod and breaks with each restart. |
| Scraping backend2's endpoint too | ADR 0023 §9 | Its grant would reach backend2's API, and backend2 retires with the parallel run; Q2 (ii) keeps it open. |
| The `Probe` resource for the public URLs | "Monitoring support considerations" (5.0) | Not supported on OpenShift Container Platform 5.0. |
| An external uptime service | research: QUESTIONS 36 A | Not chosen by the maintainer (ADR 0023, "Alternatives considered"). |
| A dedicated Alertmanager for user-defined projects | "Enable a separate Alertmanager instance" (5.0) | Two more pods on the hub for one project's alerts; Q3 (b) keeps it open. |
| Rules in `openshift-monitoring` or a custom Prometheus | "Monitoring support considerations" (5.0) | Not supported. |

## References

- research: DECISIONS 36 (monitoring), 41 (read-only parallel run), 42 (staging on the hub); DECISIONS R2, R9 (D33, D34), R15 (D85), R23 (D116), R43 (D195); research: QUESTIONS 36; research: SYNTHESIS §8.2 (O13).
- [ADR 0003](0003-cut-over-one-rehearsed-flip-then-a-read-only-parallel-run.md) §7; [ADR 0013](0013-rich-text-editor-and-html-sanitiser.md) §6 and follow-up 6; [ADR 0014](0014-one-host-backend3-microshift-verseghy-gimnazium-net.md); [ADR 0015](0015-media-separate-static-server-media-library-image-optimisatio.md) §3, §6; [ADR 0016](0016-no-redis-in-memory-cache-postgres-queue-cronjob-tasks.md) §3; [ADR 0023](0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) "Platform", §3, §7, §9, §11 and follow-up 5; [ADR 0026](0026-backend2-unchanged-and-running-until-decommissioning.md); [ADR 0108](0108-sanitised-copies-of-unverified-rich-text-bodies-cached-in-me.md) §4 and its follow-up work.
- [cutover.md](../cutover.md) §10, §11, §13; [editor.md](../editor.md) §7.7, §8.2, §8.3; the [design overview](../README.md), Open questions.
- `AGENTS.md`, "Metrics"; `tests/requests/metrics.rs`; `src/controllers/metrics.rs`, `src/controllers/metrics/runtime.rs`, `src/controllers/metrics/uploads.rs`; `src/domain/http_metrics.rs`.
- website_k8s@f727496:verseghy-website/backend3/, verseghy-website/media/, verseghy-website/postgres/, verseghy-website/staging/.
- Monitoring stack for Red Hat OpenShift 5.0: [Specify how a service is monitored](https://docs.redhat.com/en/documentation/monitoring_stack_for_red_hat_openshift/5.0/configure-monitoring_specifying_how_a_service_is_monitored); [Example service endpoint authentication settings](https://docs.redhat.com/en/documentation/monitoring_stack_for_red_hat_openshift/5.0/configure-monitoring_example_service_endpoint_authentication_settings); [Set scrape intervals, evaluation intervals, and enforced limits for user-defined projects](https://docs.redhat.com/en/documentation/monitoring_stack_for_red_hat_openshift/5.0/optimize-monitoring_setting_scrape_and_evaluation_intervals_limits_for_user_defined_projects); [Modify retention time and size for Prometheus metrics data](https://docs.redhat.com/en/documentation/monitoring_stack_for_red_hat_openshift/5.0/administer-monitoring_modifying_retention_time_and_size_for_prometheus_metrics_data); [Monitoring support considerations](https://docs.redhat.com/en/documentation/monitoring_stack_for_red_hat_openshift/5.0/troubleshoot-monitoring_support_considerations); [Understand alert routing for user-defined projects](https://docs.redhat.com/en/documentation/monitoring_stack_for_red_hat_openshift/5.0/configure-monitoring_understanding_alert_routing_for_user_defined_projects); [Configure alert routing for user-defined projects](https://docs.redhat.com/en/documentation/monitoring_stack_for_red_hat_openshift/5.0/configure-monitoring_configuring_alert_routing_for_user_defined_projects); [Enable a separate Alertmanager instance for user-defined alert routing](https://docs.redhat.com/en/documentation/monitoring_stack_for_red_hat_openshift/5.0/configure-monitoring_enabling_a_separate_alertmanager_instance_for_user_defined_alert_routing); [Cluster Monitoring Operator configuration reference](https://docs.redhat.com/en/documentation/monitoring_stack_for_red_hat_openshift/5.0/reference-monitoring_cluster_monitoring_operator_configuration_reference).
- Red Hat Advanced Cluster Management for Kubernetes 2.17: observability (the metrics collector federates from the managed cluster's Prometheus; [Federate user workloads from Cluster Observability Operator](https://docs.redhat.com/en/documentation/red_hat_advanced_cluster_management_for_kubernetes/2.17/observe-obs_mcoa_federate)); the cluster-proxy add-on ([Access the managed cluster kube-apiserver](https://docs.redhat.com/en/documentation/red_hat_advanced_cluster_management_for_kubernetes/2.17/deploy-cluster_proxy_access), [Configure cluster proxy add-ons for hub clusters and managed clusters](https://docs.redhat.com/en/documentation/red_hat_advanced_cluster_management_for_kubernetes/2.17/deploy-cluster_proxy_addon_config_hub_managed), [Configure proxy settings for cluster proxy add-ons](https://docs.redhat.com/en/documentation/red_hat_advanced_cluster_management_for_kubernetes/2.17/deploy-cluster_proxy_addon_settings), whose agent on the managed cluster needs access to the hub cluster), whose access to other services of a managed cluster is documented for OpenShift Container Platform clusters only.
- Red Hat build of MicroShift 4.20: the optional `microshift-observability` OpenTelemetry collector.
- Kubernetes 1.22: in a cluster created with 1.22 or later, the default aggregated `edit` and `admin` roles no longer grant writes to Endpoints and EndpointSlices (the mitigation for CVE-2021-25740; Kubernetes documentation, "Using RBAC Authorization").
- postgres_exporter: its multi-target `/probe` endpoint (project README).
