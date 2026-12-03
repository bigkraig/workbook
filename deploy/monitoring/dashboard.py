"""Build the Workbook Grafana dashboard.

    python3 dashboard.py > workbook-dashboard.yaml      # the ConfigMap Grafana's sidecar loads

The tenant repo keeps the output as manifests/workbook/dashboard.yaml; edit here and regenerate, not there.
Metrics come from the API's /metrics (api/src/metrics.rs), kube-state-metrics, CloudNativePG and the site probe;
the log panels read Loki.
"""
import json

NS = 'namespace="workbook"'
PROM = {"type": "prometheus", "uid": "${datasource}"}
LOKI = {"type": "loki", "uid": "loki"}

panels = []
_y = 0
_id = 0


def _next_id():
    global _id
    _id += 1
    return _id


def row(title):
    global _y
    panels.append({"id": _next_id(), "type": "row", "title": title, "collapsed": False,
                   "gridPos": {"x": 0, "y": _y, "w": 24, "h": 1}, "panels": []})
    _y += 1


def target(expr, legend=None, instant=False, ref="A", table=False):
    t = {"datasource": PROM, "expr": expr, "refId": ref, "editorMode": "code"}
    if legend is not None:
        t["legendFormat"] = legend
    if instant:
        t.update(instant=True, range=False)
    else:
        t["range"] = True
    if table:
        t["format"] = "table"
    return t


def stat(title, expr, x, w=3, h=4, unit="short", steps=None, mappings=None, description=None, decimals=None, text=None):
    steps = steps or [{"color": "blue", "value": None}]
    defaults = {"unit": unit, "color": {"mode": "thresholds"},
                "thresholds": {"mode": "absolute", "steps": steps}, "mappings": mappings or []}
    if decimals is not None:
        defaults["decimals"] = decimals
    t = target(expr, instant=True, legend=text)
    options = {"reduceOptions": {"calcs": ["lastNotNull"], "fields": "", "values": False},
               "colorMode": "value", "graphMode": "none", "textMode": "name" if text else "auto",
               "justifyMode": "auto", "orientation": "auto"}
    p = {"id": _next_id(), "type": "stat", "title": title, "datasource": PROM,
         "gridPos": {"x": x, "y": _y, "w": w, "h": h}, "targets": [t],
         "fieldConfig": {"defaults": defaults, "overrides": []}, "options": options}
    if description:
        p["description"] = description
    panels.append(p)


def series(title, targets, x, w, h=8, unit="short", stack=False, description=None, minimum=0, maximum=None):
    custom = {"drawStyle": "line", "lineWidth": 1, "fillOpacity": 25 if stack else 8, "showPoints": "never",
              "spanNulls": False, "stacking": {"mode": "normal" if stack else "none", "group": "A"}}
    defaults = {"unit": unit, "custom": custom, "color": {"mode": "palette-classic"}}
    if minimum is not None:
        defaults["min"] = minimum
    if maximum is not None:
        defaults["max"] = maximum
    for i, t in enumerate(targets):
        t["refId"] = "ABCDEFGH"[i]
    p = {"id": _next_id(), "type": "timeseries", "title": title, "datasource": PROM,
         "gridPos": {"x": x, "y": _y, "w": w, "h": h}, "targets": targets,
         "fieldConfig": {"defaults": defaults, "overrides": []},
         "options": {"legend": {"displayMode": "list", "placement": "bottom", "showLegend": True, "calcs": []},
                     "tooltip": {"mode": "multi", "sort": "desc"}}}
    if description:
        p["description"] = description
    panels.append(p)


def routes_table(x, w, h):
    by = "sum by (route)"
    req = f"workbook_http_requests_total{{{NS}}}"
    bucket = f"workbook_http_request_duration_seconds_bucket{{{NS}}}"
    exprs = [
        ("Requests", f"{by} (increase({req}[$__range]))", "short", 0),
        ("5xx", f"{by} (rate(workbook_http_requests_total{{{NS},status=~\"5..\"}}[$__range])) / {by} (rate({req}[$__range]))", "percentunit", 2),
        ("p50", f"histogram_quantile(0.50, sum by (le, route) (rate({bucket}[$__range])))", "s", None),
        ("p95", f"histogram_quantile(0.95, sum by (le, route) (rate({bucket}[$__range])))", "s", None),
        ("p99", f"histogram_quantile(0.99, sum by (le, route) (rate({bucket}[$__range])))", "s", None),
    ]
    targets, overrides, rename = [], [], {"route": "Route"}
    for i, (name, expr, unit, decimals) in enumerate(exprs):
        ref = "ABCDE"[i]
        targets.append(target(expr, instant=True, ref=ref, table=True))
        rename[f"Value #{ref}"] = name
        props = [{"id": "unit", "value": unit}]
        if decimals is not None:
            props.append({"id": "decimals", "value": decimals})
        overrides.append({"matcher": {"id": "byName", "options": name}, "properties": props})
    panels.append({
        "id": _next_id(), "type": "table", "title": "Routes (over the selected time range)", "datasource": PROM,
        "gridPos": {"x": x, "y": _y, "w": w, "h": h}, "targets": targets,
        "fieldConfig": {"defaults": {"custom": {"align": "auto", "filterable": True}}, "overrides": overrides},
        "transformations": [
            {"id": "merge", "options": {}},
            {"id": "organize", "options": {"excludeByName": {"Time": True}, "renameByName": rename}},
            {"id": "sortBy", "options": {"sort": [{"field": "Requests", "desc": True}]}},
        ],
        "options": {"showHeader": True, "cellHeight": "sm", "footer": {"show": False}},
    })


def logs(title, expr, x, w, h, description=None):
    p = {"id": _next_id(), "type": "logs", "title": title, "datasource": LOKI,
         "gridPos": {"x": x, "y": _y, "w": w, "h": h},
         "targets": [{"datasource": LOKI, "expr": expr, "refId": "A", "queryType": "range", "maxLines": 200}],
         "options": {"showTime": True, "wrapLogMessage": True, "prettifyLogMessage": False, "enableLogDetails": True,
                     "sortOrder": "Descending", "dedupStrategy": "none", "showLabels": False}}
    if description:
        p["description"] = description
    panels.append(p)


def advance(h):
    global _y
    _y += h


UP_DOWN = [{"type": "value", "options": {"0": {"text": "Down", "color": "red"}, "1": {"text": "Up", "color": "green"}}}]
RED_GREEN = [{"color": "red", "value": None}, {"color": "green", "value": 1}]
REQ = f"workbook_http_requests_total{{{NS}}}"
BUCKET = f"workbook_http_request_duration_seconds_bucket{{{NS}}}"
RATE = "[$__rate_interval]"

# ── Now ──────────────────────────────────────────────────────────────────────
row("Now")
stat("Site", 'min(probe_success{job="workbook-site"})', 0, steps=RED_GREEN, mappings=UP_DOWN,
     description="The probe of https://workbook.birdstreetexotics.com/ from inside the cluster: Traefik, the certificate and the sign-in gate answering.")
stat("API", f'max(up{{job="workbook/workbook-api"}})', 3, steps=RED_GREEN, mappings=UP_DOWN,
     description="Prometheus can scrape the API's /metrics.")
stat("Database", f"min(workbook_db_up{{{NS}}})", 6, steps=RED_GREEN, mappings=UP_DOWN,
     description="The API got a database connection at its last try (every 15 s).")
stat("Build", f"max by (version) (workbook_build_info{{{NS}}})", 9, text="{{version}}",
     description="The API version that is running.")
stat("Requests / s", f"sum(rate({REQ}[5m]))", 12, unit="reqps", decimals=2)
stat("5xx ratio (5 m)", f'sum(rate(workbook_http_requests_total{{{NS},status=~"5.."}}[5m])) / sum(rate({REQ}[5m])) or vector(0)', 15,
     unit="percentunit", decimals=2,
     steps=[{"color": "green", "value": None}, {"color": "orange", "value": 0.005}, {"color": "red", "value": 0.02}])
stat("p95 (5 m)", f"histogram_quantile(0.95, sum by (le) (rate({BUCKET}[5m])))", 18, unit="s",
     steps=[{"color": "green", "value": None}, {"color": "orange", "value": 0.75}, {"color": "red", "value": 1.5}])
stat("Alerts firing", 'count(ALERTS{alertstate="firing", namespace="workbook"}) or vector(0)', 21,
     steps=[{"color": "green", "value": None}, {"color": "red", "value": 1}])
advance(4)

# ── People ───────────────────────────────────────────────────────────────────
row("People")
stat("Invited", f"sum(workbook_invitations{{{NS}}})", 0, h=4, description="Addresses on the list (owners aren't counted).")
stat("Signed in at least once", f'sum(workbook_invitations{{{NS},state="accepted"}})', 3, h=4)
stat("Haven't signed in yet", f'sum(workbook_invitations{{{NS},state="pending"}})', 6, h=4)
stat("Turned away (24 h)", f'sum(increase(workbook_access_total{{{NS},outcome=~"stranger|locked|unknown"}}[24h])) or vector(0)', 9, h=4, decimals=0,
     steps=[{"color": "green", "value": None}, {"color": "orange", "value": 1}],
     description="Requests from someone signed in but not invited (stranger), with no identity from the gate (unknown), or refused because no owner is configured (locked).")
series("Requests by who was asking", [target(f"sum by (outcome) (rate(workbook_access_total{{{NS}}}{RATE}))", "{{outcome}}")],
       12, 12, h=8, unit="reqps", stack=True,
       description="owner and invited are let in. stranger = signed in, not invited. unknown = the gate didn't say who (it should always). locked = no owners configured.")
advance(4)
series("Invitations", [target(f"sum by (state) (workbook_invitations{{{NS}}})", "{{state}}")], 0, 12, h=4, stack=True)
advance(4)

# ── Limits ───────────────────────────────────────────────────────────────────
row("Limits and abuse")
LIMITED = f"workbook_limited_total{{{NS}}}"
stat("Turned away by a limit (24 h)", f"sum(increase({LIMITED}[24h])) or vector(0)", 0, w=4, decimals=0,
     steps=[{"color": "green", "value": None}, {"color": "orange", "value": 1}, {"color": "red", "value": 500}],
     description="429 (one caller over a rate limit) and 503 (too many requests at once). api/src/limits.rs.")
stat("Not invited (24 h)", f'sum(increase(workbook_access_total{{{NS},outcome="stranger"}}[24h])) or vector(0)', 4, w=4, decimals=0,
     steps=[{"color": "green", "value": None}, {"color": "orange", "value": 50}, {"color": "red", "value": 1000}],
     description="Requests from people who signed in but aren't invited. Anyone with an Apple ID can get this far.")
stat("Busiest second (24 h)", f"max_over_time(sum(workbook_http_in_flight{{{NS}}})[24h:1m])", 8, w=4, decimals=0,
     steps=[{"color": "green", "value": None}, {"color": "orange", "value": 32}, {"color": "red", "value": 60}],
     description="Most requests being answered at once, sampled each minute. The API turns requests away at 64.")
series("Turned away, by limit", [target(f"sum by (limit) (rate({LIMITED}{RATE}))", "{{limit}}")], 12, 12, h=8, unit="reqps", stack=True,
       description="all = a caller's overall rate. search = text search. write = invitations. client_events = error reports. busy = too many at once (503).")
advance(4)
logs("Who was turned away", '{namespace="workbook", app="workbook-api"} | json | fields_message="request" | fields_status=~"429|503"'
     ' | line_format "{{.fields_status}} {{.fields_method}} {{.fields_route}}  {{.fields_who}} {{.fields_email}}  {{.fields_agent}}"',
     0, 12, 8, description="The request lines of 429 and 503 answers: who, on what route, with what client.")
series("Refused by status", [target(f'sum by (status) (rate(workbook_http_requests_total{{{NS},status=~"400|401|403|413|429|503"}}{RATE}))', "{{status}}")],
       12, 12, h=4, unit="reqps", stack=True)
advance(8)

# ── Traffic ──────────────────────────────────────────────────────────────────
row("Traffic")
series("Request rate by status", [target(f"sum by (status) (rate({REQ}{RATE}))", "{{status}}")], 0, 12, unit="reqps", stack=True)
series("Error ratio", [
    target(f'sum(rate(workbook_http_requests_total{{{NS},status=~"5.."}}{RATE})) / sum(rate({REQ}{RATE}))', "5xx"),
    target(f'sum(rate(workbook_http_requests_total{{{NS},status=~"4.."}}{RATE})) / sum(rate({REQ}{RATE}))', "4xx"),
], 12, 6, unit="percentunit", maximum=1)
series("In flight", [target(f"sum(workbook_http_in_flight{{{NS}}})", "requests")], 18, 6)
advance(8)
series("Latency", [
    target(f"histogram_quantile(0.50, sum by (le) (rate({BUCKET}{RATE})))", "p50"),
    target(f"histogram_quantile(0.95, sum by (le) (rate({BUCKET}{RATE})))", "p95"),
    target(f"histogram_quantile(0.99, sum by (le) (rate({BUCKET}{RATE})))", "p99"),
], 0, 12, unit="s")
series("p95 by route (10 slowest)", [
    target(f"topk(10, histogram_quantile(0.95, sum by (le, route) (rate({BUCKET}{RATE}))))", "{{route}}"),
], 12, 12, unit="s")
advance(8)
routes_table(0, 24, 11)
advance(11)

# ── Apps ─────────────────────────────────────────────────────────────────────
row("Web and iPhone")
EVENTS = f"workbook_client_events_total{{{NS}}}"
stat("Crashes and hangs (24 h)", f'sum(increase(workbook_client_events_total{{{NS},kind=~"crash|hang"}}[24h])) or vector(0)', 0, decimals=0,
     steps=[{"color": "green", "value": None}, {"color": "red", "value": 1}],
     description="iPhone crashes and hangs (reported by iOS at a later launch) and web pages that threw while rendering.")
stat("Errors (24 h)", f'sum(increase(workbook_client_events_total{{{NS},kind="error"}}[24h])) or vector(0)', 3, decimals=0,
     steps=[{"color": "green", "value": None}, {"color": "orange", "value": 1}])
stat("Failed API calls (24 h)", f'sum(increase(workbook_client_events_total{{{NS},kind="api_error"}}[24h])) or vector(0)', 6, decimals=0,
     steps=[{"color": "green", "value": None}, {"color": "orange", "value": 1}],
     description="Calls the apps saw fail with a 5xx or no answer at all.")
series("Reports by app and kind", [
    target(f'sum by (client, kind) (increase(workbook_client_events_total{{{NS},kind!="vital"}}[$__interval]))', "{{client}} {{kind}}"),
], 9, 15, h=8, stack=True)
advance(4)
stat("LCP p75 (24 h)", f'histogram_quantile(0.75, sum by (le) (rate(workbook_client_vital_seconds_bucket{{{NS},name="LCP"}}[24h])))', 0, unit="s",
     steps=[{"color": "green", "value": None}, {"color": "orange", "value": 2.5}, {"color": "red", "value": 4}],
     description="Largest contentful paint: how long until the page's main content showed. Good is under 2.5 s.")
stat("INP p75 (24 h)", f'histogram_quantile(0.75, sum by (le) (rate(workbook_client_vital_seconds_bucket{{{NS},name="INP"}}[24h])))', 3, unit="s",
     steps=[{"color": "green", "value": None}, {"color": "orange", "value": 0.2}, {"color": "red", "value": 0.5}],
     description="Interaction to next paint: how long a tap or click took to show a result. Good is under 0.2 s.")
stat("CLS p75 (24 h)", f"histogram_quantile(0.75, sum by (le) (rate(workbook_client_cls_bucket{{{NS}}}[24h])))", 6, unit="short", decimals=2,
     steps=[{"color": "green", "value": None}, {"color": "orange", "value": 0.1}, {"color": "red", "value": 0.25}],
     description="Cumulative layout shift: how much the page jumped around while loading. Good is under 0.1.")
advance(4)
logs("What the apps reported", '{namespace="workbook", app="workbook-api"} |= "client event" | json | fields_kind != "vital"'
     ' | line_format "{{.fields_client}} {{.fields_kind}}  {{.fields_text}}  [{{.fields_route}}]  {{.fields_app_version}} {{.fields_os}}"',
     0, 24, 8, description="Each error, crash, hang and failed call, newest first. Open a line for its stack.")
advance(8)

# ── Database ─────────────────────────────────────────────────────────────────
row("Database")
series("Connections", [
    target(f"sum(workbook_db_pool_size{{{NS}}})", "open"),
    target(f"sum(workbook_db_pool_size{{{NS}}}) - sum(workbook_db_pool_idle{{{NS}}})", "in use"),
    target(f"sum(workbook_db_pool_max{{{NS}}})", "limit"),
], 0, 8, h=7)
series("Wait for a connection", [target(f"max(workbook_db_pool_acquire_seconds{{{NS}}})", "wait")], 8, 8, h=7, unit="s")
series("Size on disk", [
    target(f"sum(cnpg_pg_database_size_bytes{{{NS}}})", "databases"),
    target(f"max(kube_persistentvolumeclaim_resource_requests_storage_bytes{{{NS}}})", "volume"),
], 16, 8, h=7, unit="bytes")
advance(7)
stat("Vehicles", f"max(workbook_vehicles{{{NS}}})", 0, decimals=0)
stat("Documents", f"max(workbook_documents{{{NS}}})", 3, decimals=0)
stat("Postgres", f'min(cnpg_collector_up{{{NS}}})', 6, steps=RED_GREEN, mappings=UP_DOWN)
stat("Restarts (24 h)", f'sum(increase(kube_pod_container_status_restarts_total{{{NS}}}[24h])) or vector(0)', 9, decimals=0,
     steps=[{"color": "green", "value": None}, {"color": "orange", "value": 1}],
     description="Container restarts across the API, web and database pods.")
advance(4)

# ── Logs ─────────────────────────────────────────────────────────────────────
row("Logs")
logs("Warnings and errors", '{namespace="workbook", level=~"warn|error"} != "client event"', 0, 12, 10,
     description="From every Workbook pod. A line's request_id finds the rest of that request.")
logs("Failed requests (5xx)", '{namespace="workbook", app="workbook-api"} | json | fields_message="request" | fields_status >= 500'
     ' | line_format "{{.fields_status}} {{.fields_method}} {{.fields_path}}  {{.fields_ms}} ms  {{.fields_who}} {{.fields_email}}  {{.fields_request_id}}"',
     12, 12, 10)
advance(10)

dashboard = {
    "uid": "workbook",
    "title": "Workbook",
    "description": "The site, who is using it, traffic and latency by route, what the web and iPhone apps report, the database and the logs.",
    "tags": ["workbook"],
    "schemaVersion": 41,
    "version": 1,
    "editable": True,
    "graphTooltip": 1,
    "timezone": "browser",
    "refresh": "1m",
    "time": {"from": "now-6h", "to": "now"},
    "timepicker": {},
    "fiscalYearStartMonth": 0,
    "weekStart": "",
    "annotations": {"list": [
        {"builtIn": 1, "datasource": {"type": "grafana", "uid": "-- Grafana --"}, "enable": True, "hide": True,
         "iconColor": "rgba(0, 211, 255, 1)", "name": "Annotations & Alerts", "type": "dashboard"},
        {"datasource": PROM, "enable": True, "hide": False, "iconColor": "blue", "name": "Deploys",
         "expr": f"max by (version) (workbook_build_info{{{NS}}}) unless max by (version) (workbook_build_info{{{NS}}} offset 5m)",
         "titleFormat": "Deploy", "textFormat": "{{version}}", "step": "60s"},
    ]},
    "links": [],
    "templating": {"list": [
        {"name": "datasource", "label": "Data source", "type": "datasource", "query": "prometheus",
         "current": {"selected": False, "text": "Prometheus", "value": "prometheus"},
         "hide": 0, "includeAll": False, "multi": False, "options": [], "refresh": 1, "regex": ""},
    ]},
    "panels": panels,
}



# ── More dashboards: logs and traces ─────────────────────────────────────────
TEMPO = {"type": "tempo", "uid": "tempo"}
API = '{namespace="workbook", app="workbook-api"}'
REQUESTS = API + ' | json | fields_message="request"'


def begin():
    """Start a new dashboard's panel list."""
    global panels, _y, _id
    panels, _y, _id = [], 0, 0
    return panels


def loki_series(title, expr, legend, x, w, h=8, unit="short", stack=True, description=None):
    p = {"id": _next_id(), "type": "timeseries", "title": title, "datasource": LOKI,
         "gridPos": {"x": x, "y": _y, "w": w, "h": h},
         "targets": [{"datasource": LOKI, "expr": expr, "legendFormat": legend, "refId": "A", "queryType": "range"}],
         "fieldConfig": {"defaults": {"unit": unit, "min": 0, "color": {"mode": "palette-classic"},
                                      "custom": {"drawStyle": "bars", "fillOpacity": 60, "lineWidth": 0, "showPoints": "never",
                                                 "stacking": {"mode": "normal" if stack else "none", "group": "A"}}},
                         "overrides": []},
         "options": {"legend": {"displayMode": "list", "placement": "bottom", "showLegend": True, "calcs": []},
                     "tooltip": {"mode": "multi", "sort": "desc"}}}
    if description:
        p["description"] = description
    panels.append(p)


def loki_stat(title, expr, x, w=4, h=4, steps=None, description=None):
    p = {"id": _next_id(), "type": "stat", "title": title, "datasource": LOKI,
         "gridPos": {"x": x, "y": _y, "w": w, "h": h},
         "targets": [{"datasource": LOKI, "expr": expr, "refId": "A", "queryType": "instant"}],
         "fieldConfig": {"defaults": {"unit": "short", "decimals": 0, "noValue": "0", "color": {"mode": "thresholds"},
                                      "thresholds": {"mode": "absolute", "steps": steps or [{"color": "green", "value": None}, {"color": "red", "value": 1}]}},
                         "overrides": []},
         "options": {"reduceOptions": {"calcs": ["lastNotNull"], "fields": "", "values": False},
                     "colorMode": "value", "graphMode": "none", "textMode": "auto"}}
    if description:
        p["description"] = description
    panels.append(p)


def loki_table(title, expr, x, w, h, description=None):
    """An instant LogQL metric query (topk …) as a table, biggest first."""
    p = {"id": _next_id(), "type": "table", "title": title, "datasource": LOKI,
         "gridPos": {"x": x, "y": _y, "w": w, "h": h},
         "targets": [{"datasource": LOKI, "expr": expr, "refId": "A", "queryType": "instant"}],
         "fieldConfig": {"defaults": {"custom": {"align": "auto", "filterable": True}}, "overrides": []},
         "transformations": [
             {"id": "organize", "options": {"excludeByName": {"Time": True}, "renameByName": {"Value #A": "Count"}}},
             {"id": "sortBy", "options": {"sort": [{"field": "Count", "desc": True}]}}],
         "options": {"showHeader": True, "cellHeight": "sm", "footer": {"show": False}}}
    if description:
        p["description"] = description
    panels.append(p)


def traces(title, query, x, w, h=9, description=None):
    p = {"id": _next_id(), "type": "table", "title": title, "datasource": TEMPO,
         "gridPos": {"x": x, "y": _y, "w": w, "h": h},
         "targets": [{"refId": "A", "datasource": TEMPO, "queryType": "traceql", "query": query, "limit": 30, "tableType": "traces"}],
         "fieldConfig": {"defaults": {"custom": {"filterable": True}}, "overrides": []},
         "options": {"showHeader": True, "cellHeight": "sm"}}
    if description:
        p["description"] = description
    panels.append(p)


def board(uid, title, description, panels, variables=()):
    return {
        "uid": uid, "title": title, "description": description, "tags": ["workbook"], "schemaVersion": 41, "version": 1,
        "editable": True, "graphTooltip": 1, "timezone": "browser", "refresh": "1m",
        "time": {"from": "now-6h", "to": "now"}, "timepicker": {},
        "annotations": {"list": [{"builtIn": 1, "datasource": {"type": "grafana", "uid": "-- Grafana --"}, "enable": True,
                                  "hide": True, "iconColor": "rgba(0, 211, 255, 1)", "name": "Annotations & Alerts", "type": "dashboard"}]},
        "links": [{"type": "dashboards", "tags": ["workbook"], "title": "Workbook", "asDropdown": True, "icon": "external link"}],
        "templating": {"list": list(variables)},
        "panels": panels,
    }


def textbox(name, label, default=""):
    return {"name": name, "label": label, "type": "textbox", "query": default,
            "current": {"text": default, "value": default}, "options": [{"selected": True, "text": default, "value": default}], "hide": 0}


RANGE = "[$__range]"
STEP = "[$__interval]"

# ── Workbook logs ────────────────────────────────────────────────────────────
logs_panels = begin()
row("Now (over the selected time range)")
loki_stat("Errors", f'sum(count_over_time({{namespace="workbook", level="error"}} {RANGE}))', 0)
loki_stat("Warnings", f'sum(count_over_time({{namespace="workbook", level="warn"}} != "client event" {RANGE}))', 4,
          steps=[{"color": "green", "value": None}, {"color": "orange", "value": 1}])
loki_stat("Panics", f'sum(count_over_time({{namespace="workbook"}} |= "panicked at" {RANGE}))', 8)
loki_stat("5xx responses", f"sum(count_over_time({REQUESTS} | fields_status >= 500 {RANGE}))", 12)
loki_stat("Slow requests (> 1 s)", f"sum(count_over_time({REQUESTS} | fields_ms > 1000 {RANGE}))", 16,
          steps=[{"color": "green", "value": None}, {"color": "orange", "value": 1}])
loki_stat("Slow statements", f'sum(count_over_time({API} |= "slow statement" {RANGE}))', 20,
          steps=[{"color": "green", "value": None}, {"color": "orange", "value": 1}],
          description="Statements the database took more than 100 ms to answer.")
advance(4)

row("Volume")
loki_series("Lines by level", f'sum by (level) (count_over_time({{namespace="workbook", app=~"$app"}} {STEP}))', "{{level}}", 0, 12,
            description="Lines without a level are the web's and the database's plain-text logs.")
loki_series("Lines by app", f'sum by (app) (count_over_time({{namespace="workbook", app=~"$app"}} {STEP}))', "{{app}}", 12, 12)
advance(8)

row("What is going wrong")
loki_table("Most frequent error and warning messages",
           f'topk(20, sum by (app, level, fields_message) (count_over_time({{namespace="workbook", level=~"warn|error"}} | json | __error__="" {RANGE})))',
           0, 12, 9)
logs("Errors and warnings", '{namespace="workbook", app=~"$app", level=~"warn|error"} != "client event" |~ "(?i)$search"', 12, 12, 9,
     description="Without what the web and iPhone report (those are below).")
advance(9)

row("Requests (from request lines)")
loki_series("Responses by status class",
            f'sum by (class) (count_over_time({REQUESTS} | label_format class=`{{{{ substr 0 1 .fields_status }}}}xx` {STEP}))', "{{class}}", 0, 8)
loki_table("Slowest routes (p95 ms)",
           f'topk(15, quantile_over_time(0.95, {REQUESTS} | unwrap fields_ms | __error__="" {RANGE}) by (fields_route))', 8, 8, 8)
loki_table("Busiest people (requests)",
           f'topk(15, sum by (fields_email, fields_who) (count_over_time({REQUESTS} | fields_email != "" {RANGE})))', 16, 8, 8,
           description="By the signed-in address on each request line.")
advance(8)
loki_series("Refused requests by status (400, 401, 403, 413, 429, 503)",
            f'sum by (fields_status) (count_over_time({REQUESTS} | fields_status=~"400|401|403|413|429|503" {STEP}))', "{{fields_status}}", 0, 12)
loki_table("Refused requests by person and status",
           f'topk(20, sum by (fields_email, fields_who, fields_status) (count_over_time({REQUESTS} | fields_status=~"401|403|413|429|503" {RANGE})))', 12, 12, 8,
           description="Someone hammering a limit, or a stranger knocking again and again, shows at the top.")
advance(8)
logs("Failed requests (5xx)", REQUESTS + ' | fields_status >= 500'
     ' | line_format "{{.fields_status}} {{.fields_method}} {{.fields_path}}  {{.fields_ms}} ms  {{.fields_who}} {{.fields_email}}  {{.fields_request_id}}"', 0, 12, 9)
logs("Slow requests (> 1 s)", REQUESTS + ' | fields_ms > 1000'
     ' | line_format "{{.fields_ms}} ms  {{.fields_status}} {{.fields_method}} {{.fields_path}}  {{.fields_who}} {{.fields_email}}  {{.fields_request_id}}"', 12, 12, 9)
advance(9)

row("Web and iPhone")
loki_series("Reports by client and kind",
            f'sum by (fields_client, fields_kind) (count_over_time({API} | json | fields_message="client event" | fields_kind != "vital" {STEP}))',
            "{{fields_client}} {{fields_kind}}", 0, 8)
logs("Errors, crashes, hangs and failed calls", API + ' | json | fields_message="client event" | fields_kind != "vital"'
     ' | line_format "{{.fields_client}} {{.fields_kind}} {{.fields_app_version}} {{.fields_route}}  {{.fields_text}}"', 8, 16, 8,
     description="The request line with the same request id says who sent it.")
advance(8)

row("Everything")
logs("All lines", '{namespace="workbook", app=~"$app"} |~ "(?i)$search"', 0, 24, 12,
     description="Search filters this and the errors panel. A line's trace_id opens its trace.")
advance(12)

logs_board = board("workbook-logs", "Workbook logs",
                   "Errors, slow and refused requests, who is busiest, what the web and iPhone report, and every line, from Loki.",
                   logs_panels, [
    {"name": "app", "label": "App", "type": "query", "datasource": LOKI, "query": {"type": 1, "label": "app", "stream": '{namespace="workbook"}'},
     "definition": "", "includeAll": True, "multi": True, "allValue": ".+", "current": {"text": "All", "value": "$__all"}, "refresh": 2, "hide": 0},
    textbox("search", "Search"),
])

# ── Workbook traces ──────────────────────────────────────────────────────────
traces_panels = begin()
SVC = 'resource.service.name="workbook-api"'
row("Traces")
traces("Failed requests", f"{{ {SVC} && status = error }}", 0, 12, description="Answers of 500 and up. Open one to see where the time went.")
traces("Slow requests", f"{{ {SVC} && kind = server && duration > $slow }}", 12, 12, description="Longer than Slow, set at the top.")
advance(9)
traces("Text searches", f'{{ {SVC} && name =~ ".*/search" }}', 0, 12, description="The most expensive thing the API does.")
traces("From people who aren't invited", f'{{ {SVC} && span.workbook.who =~ "stranger|unknown|locked" }}', 12, 12)
advance(9)
traces("Recent", f"{{ {SVC} }}", 0, 24, h=10)
advance(10)
row("Logs of one trace")
logs("Lines carrying the Trace id at the top", '{namespace="workbook"} |= "$trace_id" | __error__=""', 0, 24, 10,
     description="Paste a trace id into Trace id; empty shows everything. Slow statements show their SQL here.")
advance(10)
traces_board = board("workbook-traces", "Workbook traces",
                     "Failed and slow requests from Tempo, with the log lines of one trace. The API sends a span per request.",
                     traces_panels, [
    {"name": "slow", "label": "Slow", "type": "custom", "query": "250ms,500ms,1s,2s,5s",
     "current": {"text": "500ms", "value": "500ms"},
     "options": [{"text": v, "value": v, "selected": v == "500ms"} for v in ["250ms", "500ms", "1s", "2s", "5s"]], "hide": 0},
    textbox("trace_id", "Trace id"),
])

dashboard["links"] = [{"type": "dashboards", "tags": ["workbook"], "title": "Workbook", "asDropdown": True, "icon": "external link"}]


def configmap(name, key, body):
    out = ["apiVersion: v1", "kind: ConfigMap", "metadata:", f"  name: {name}", "  namespace: workbook", "  labels:",
           '    grafana_dashboard: "1"', "  annotations:", "    grafana_folder: Workbook", "data:", f"  {key}.json: |-"]
    out += ["    " + line for line in json.dumps(body, indent=1).splitlines()]
    return "\n".join(out)


if __name__ == "__main__":
    print("# GENERATED by workbook deploy/monitoring/dashboard.py: edit there and regenerate, not here.")
    print("# Grafana's sidecar loads ConfigMaps labelled grafana_dashboard: \"1\" from every namespace.")
    print("\n---\n".join([
        configmap("workbook-dashboard", "workbook", dashboard),
        configmap("workbook-dashboard-logs", "workbook-logs", logs_board),
        configmap("workbook-dashboard-traces", "workbook-traces", traces_board),
    ]))
