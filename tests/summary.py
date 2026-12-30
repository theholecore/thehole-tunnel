"""Summarize the JSON lines written by compare.py."""
import json
import pathlib
import sys
from statistics import mean, median


def summarize(rows, variant):
    table = [r for r in rows if r["variant"] == variant]
    fallback = [r["h2_fallback_s"] for r in table if r["mode"] == "auto"]
    if not fallback:
        raise ValueError(f"missing fallback data for {variant}")
    for mode in ("baseline", "h2", "quic"):
        rates = [r for r in table if r["mode"] == mode and r["test"] == "bench"]
        samples = [v for r in rates for v in r["one_way_mbps"]]
        result = dict(variant=variant, mode=mode, rounds=len(samples),
                      median_mbps=median(samples), min_mbps=min(samples), max_mbps=max(samples))
        if mode != "baseline":
            idle = [r for r in table if r["mode"] == mode and r["test"] == "idle"]
            if len(idle) != len(rates) or any(r["held"] != 256 for r in idle):
                raise ValueError("missing or inconsistent idle records")
            # Sum the CPU time per process for three rounds and divide by payload GiB.
            def cpu_per_gib(r):
                seconds = sum(128 * 2**20 * 8 / (v * 1e6) for v in r["one_way_mbps"])
                return seconds * mean(r["cpu_percent_one_core"]) / 100 / (len(r["one_way_mbps"]) / 8)

            result.update(mean_cpu_pct=mean(mean(r["cpu_percent_one_core"]) for r in rates),
                          cpu_s_per_gib=mean(cpu_per_gib(r) for r in rates),
                          max_rss_mib=max(max(r["peak_mib"]) for r in rates),
                          idle_pair_mib=mean(sum(r["after_kib"]) for r in idle) / 1024,
                          delta_pair_mib=mean(r["delta_kib"] for r in idle) / 1024)
        print(json.dumps({k: round(v, 3) if isinstance(v, float) else v for k, v in result.items()}))
    print(json.dumps(dict(variant=variant, mean_fallback_s=round(mean(fallback), 4))))


if __name__ == "__main__":
    data = [json.loads(row) for row in pathlib.Path(sys.argv[1]).read_text().splitlines()]
    for name in dict.fromkeys(r["variant"] for r in data):
        summarize(data, name)
