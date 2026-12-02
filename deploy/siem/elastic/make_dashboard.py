#!/usr/bin/env python3
"""Writes kibana-dashboard.ndjson: a data view over logs-kymo-*, the Lens panels and the
"Kymo monitor" dashboard. Import it in Kibana (Stack Management > Saved objects > Import) or:

    curl -X POST "$KIBANA/api/saved_objects/_import?overwrite=true" \
         -H "kbn-xsrf: true" --form file=@kibana-dashboard.ndjson

Run this script again after changing a panel. Tested with Kibana 8.15.
"""

import json
from pathlib import Path

DATA_VIEW = "kymo-data-view"


def count():
    return {
        "label": "Events",
        "customLabel": True,
        "dataType": "number",
        "operationType": "count",
        "sourceField": "___records___",
        "isBucketed": False,
        "scale": "ratio",
        "params": {"emptyAsNull": True},
    }


def over_time():
    return {
        "label": "@timestamp",
        "dataType": "date",
        "operationType": "date_histogram",
        "sourceField": "@timestamp",
        "isBucketed": True,
        "scale": "interval",
        "params": {"interval": "auto", "includeEmptyRows": True},
    }


def top(field, label, size=10):
    return {
        "label": label,
        "customLabel": True,
        "dataType": "ip" if field.endswith(".ip") else "string",
        "operationType": "terms",
        "sourceField": field,
        "isBucketed": True,
        "scale": "ordinal",
        "params": {
            "size": size,
            "orderBy": {"type": "column", "columnId": "count"},
            "orderDirection": "desc",
            "otherBucket": True,
            "missingBucket": False,
        },
    }


def lens(oid, title, kind, columns, visualization, query=""):
    """One Lens panel on one layer; `columns` maps a column id to its definition."""
    return {
        "type": "lens",
        "id": oid,
        "attributes": {
            "title": title,
            "description": "",
            "visualizationType": kind,
            "state": {
                "datasourceStates": {
                    "formBased": {
                        "layers": {
                            "layer1": {
                                "columns": columns,
                                "columnOrder": list(columns),
                                "incompleteColumns": {},
                            }
                        }
                    }
                },
                "visualization": visualization,
                "query": {"query": query, "language": "kuery"},
                "filters": [],
            },
        },
        "references": [
            {
                "type": "index-pattern",
                "id": DATA_VIEW,
                "name": "indexpattern-datasource-layer-layer1",
            }
        ],
    }


def xy(series, x, accessors, split=None):
    layer = {
        "layerId": "layer1",
        "layerType": "data",
        "seriesType": series,
        "xAccessor": x,
        "accessors": accessors,
    }
    if split:
        layer["splitAccessor"] = split
    return {
        "legend": {"isVisible": True, "position": "right"},
        "valueLabels": "hide",
        "preferredSeriesType": series,
        "layers": [layer],
    }


def metric():
    return {"layerId": "layer1", "layerType": "data", "metricAccessor": "count"}


objects = [
    {
        "type": "index-pattern",
        "id": DATA_VIEW,
        "attributes": {
            "title": "logs-kymo-*",
            "name": "Kymo monitor",
            "timeFieldName": "@timestamp",
        },
        "references": [],
    },
    lens(
        "kymo-alerts-count",
        "Detector alerts",
        "lnsMetric",
        {"count": count()},
        metric(),
        'event.dataset : "kymo.alert"',
    ),
    lens(
        "kymo-bans-count",
        "Bans",
        "lnsMetric",
        {"count": count()},
        metric(),
        'event.dataset : "kymo.ban"',
    ),
    lens(
        "kymo-failed-signins-count",
        "Failed sign ins",
        "lnsMetric",
        {"count": count()},
        metric(),
        'event.dataset : "kymo.request" and http.response.status_code : 401 and url.path : *login',
    ),
    lens(
        "kymo-events-over-time",
        "Events over time, by kind",
        "lnsXY",
        {
            "date": over_time(),
            "dataset": top("event.dataset", "Kind", 6),
            "count": count(),
        },
        xy("bar_stacked", "date", ["count"], "dataset"),
    ),
    lens(
        "kymo-alerts-by-kind",
        "Detector alerts by attack",
        "lnsPie",
        {"kind": top("kymo.alert.kind", "Attack"), "count": count()},
        {
            "shape": "donut",
            "layers": [
                {
                    "layerId": "layer1",
                    "layerType": "data",
                    "primaryGroups": ["kind"],
                    "metrics": ["count"],
                    "numberDisplay": "value",
                    "categoryDisplay": "default",
                    "legendDisplay": "default",
                    "nestedLegend": False,
                }
            ],
        },
        'event.dataset : "kymo.alert"',
    ),
    lens(
        "kymo-top-sources",
        "Addresses behind failures, bans and alerts",
        "lnsDatatable",
        {"ip": top("source.ip", "Address"), "count": count()},
        {
            "layerId": "layer1",
            "layerType": "data",
            "columns": [{"columnId": "ip"}, {"columnId": "count"}],
        },
        'event.outcome : "failure" or event.dataset : ("kymo.ban" or "kymo.alert")',
    ),
    lens(
        "kymo-requests-by-status",
        "Failed requests by status",
        "lnsXY",
        {
            "date": over_time(),
            "status": {
                **top("http.response.status_code", "Status", 6),
                "dataType": "number",
            },
            "count": count(),
        },
        xy("bar_stacked", "date", ["count"], "status"),
        'event.dataset : "kymo.request" and event.outcome : "failure"',
    ),
    lens(
        "kymo-audit-actions",
        "Staff and player actions",
        "lnsDatatable",
        {"action": top("event.action", "Action", 15), "count": count()},
        {
            "layerId": "layer1",
            "layerType": "data",
            "columns": [{"columnId": "action"}, {"columnId": "count"}],
        },
        'event.dataset : "kymo.audit"',
    ),
    {
        "type": "search",
        "id": "kymo-security-log",
        "attributes": {
            "title": "Kymo: bans, alerts and sharing",
            "description": "",
            "columns": ["event.dataset", "event.action", "source.ip", "user.name", "message"],
            "sort": [["@timestamp", "desc"]],
            "kibanaSavedObjectMeta": {
                "searchSourceJSON": json.dumps(
                    {
                        "query": {
                            "query": 'event.dataset : ("kymo.ban" or "kymo.alert") or event.action : ("flag_shared" or "disqualified")',
                            "language": "kuery",
                        },
                        "filter": [],
                        "indexRefName": "kibanaSavedObjectMeta.searchSourceJSON.index",
                    }
                )
            },
        },
        "references": [
            {
                "type": "index-pattern",
                "id": DATA_VIEW,
                "name": "kibanaSavedObjectMeta.searchSourceJSON.index",
            }
        ],
    },
]

# (object id, type, x, y, w, h) on Kibana's 48 column grid.
layout = [
    ("kymo-alerts-count", "lens", 0, 0, 16, 7),
    ("kymo-bans-count", "lens", 16, 0, 16, 7),
    ("kymo-failed-signins-count", "lens", 32, 0, 16, 7),
    ("kymo-events-over-time", "lens", 0, 7, 32, 14),
    ("kymo-alerts-by-kind", "lens", 32, 7, 16, 14),
    ("kymo-top-sources", "lens", 0, 21, 16, 15),
    ("kymo-requests-by-status", "lens", 16, 21, 32, 15),
    ("kymo-audit-actions", "lens", 0, 36, 16, 15),
    ("kymo-security-log", "search", 16, 36, 32, 15),
]

panels, references = [], []
for n, (oid, kind, x, y, w, h) in enumerate(layout, start=1):
    index = f"p{n}"
    panels.append(
        {
            "type": kind,
            "panelIndex": index,
            "gridData": {"x": x, "y": y, "w": w, "h": h, "i": index},
            "embeddableConfig": {"enhancements": {}},
            "panelRefName": f"panel_{index}",
        }
    )
    references.append({"name": f"{index}:panel_{index}", "type": kind, "id": oid})

objects.append(
    {
        "type": "dashboard",
        "id": "kymo-monitor",
        "attributes": {
            "title": "Kymo monitor",
            "description": "Attacks, bans, failed sign ins and staff actions from the Kymo platform.",
            "panelsJSON": json.dumps(panels),
            "optionsJSON": json.dumps({"useMargins": True, "syncColors": False, "hidePanelTitles": False}),
            "timeRestore": True,
            "timeFrom": "now-24h",
            "timeTo": "now",
            "refreshInterval": {"pause": False, "value": 60000},
            "kibanaSavedObjectMeta": {
                "searchSourceJSON": json.dumps({"query": {"query": "", "language": "kuery"}, "filter": []})
            },
        },
        "references": references,
    }
)

# Tell Kibana these objects already have the current shape, so it runs no old migrations on them.
SCHEMA = {"index-pattern": "8.0.0", "lens": "8.9.0", "search": "8.0.0", "dashboard": "8.9.0"}
for o in objects:
    o["coreMigrationVersion"] = "8.8.0"
    o["typeMigrationVersion"] = SCHEMA[o["type"]]

out = Path(__file__).with_name("kibana-dashboard.ndjson")
out.write_text("".join(json.dumps(o, separators=(",", ":")) + "\n" for o in objects))
print(f"wrote {len(objects)} objects to {out}")
