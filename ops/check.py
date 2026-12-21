"""Validate the local dashboards and atlas. Requires PyYAML and promql-parser."""

import json
from pathlib import Path
import re
import sys

import promql_parser
import yaml

root = Path(__file__).resolve().parent
atlas = (root.parent / "docs/atlas.md").read_text()
config = yaml.safe_load((root / "prometheus.yml").read_text())
queries = []
for file in config["rule_files"]:
    for group in yaml.safe_load((root / file).read_text())["groups"]:
        for rule in group["rules"]:
            queries.append(rule["expr"])
            name = rule["alert"]
            assert f"\n## {name}\n" in atlas, name
            assert rule["annotations"]["runbook_url"].endswith(
                "atlas.md#" + name.lower()
            )

uids = set()
for path in (root / "grafana").glob("*.json"):
    board = json.loads(path.read_text())
    assert board["uid"] not in uids
    uids.add(board["uid"])
    assert path.name in atlas
    for panel in board["panels"]:
        queries.extend(target["expr"] for target in panel["targets"])
assert len(uids) == 4
for query in queries:
    promql_parser.parse(query)
for link in re.findall(r"\]\(([^)]+)\)", atlas):
    assert (root.parent / "docs" / link).is_file(), link
print(f"Checked {len(queries)} PromQL expressions and atlas links")

if "--scrape" in sys.argv:
    samples = {line.split()[0] for line in sys.stdin if line.startswith("meridian_")}
    assert len(samples) == 37
    names = {s.split("{")[0] for s in samples}
    for query in queries:
        assert set(re.findall(r"meridian_\w+", query)) <= names, query
        for group in re.findall(r'stage=~?"([^"]+)"', query):
            for stage in group.split("|"):
                assert f'meridian_stage_total{{stage="{stage}"}}' in samples, stage
    print("Scrape matches the dashboard and alert names")
