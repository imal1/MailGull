#!/usr/bin/env python3
"""Combine LLVM line records by canonical source path, once per executable line."""
from pathlib import Path
import argparse
import json
import os
import re

ROOT = Path(__file__).resolve().parents[1]
MINIMUM = 98
CRITICAL_MINIMUM = 95
CRITICAL = (
    "src/gmail.rs", "src/mail/credentials.rs", "src/mail/imap.rs", "src/mail/queue.rs",
    "src/mail/smtp.rs", "src/mail/sync.rs", "src/mail/wire.rs", "src/mime.rs",
    "src/oauth.rs", "src/outbox.rs", "src/store.rs", "src/update.rs",
)


def rust_test_names(log):
    # With one test thread, codesign, ditto or CoreGraphics can write between
    # libtest's "test name ... " and "ok". Check each binary's totals as well.
    names = []
    batch = []
    pending = None
    for line in log.splitlines():
        case = re.fullmatch(r"test (\S+) \.\.\. (.*)", line)
        if case:
            if pending:
                raise ValueError(f"No result for Rust test {pending}")
            pending, line = case.groups()
        if pending and line == "ok":
            batch.append(pending)
            pending = None
        if line.startswith("test result:"):
            result = re.match(r"test result: ok\. (\d+) passed; 0 failed; 0 ignored; 0 measured; 0 filtered out;", line)
            if pending or not result or int(result[1]) != len(batch):
                raise ValueError(f"Incomplete Rust test results: {line}")
            names.extend(batch)
            batch.clear()
    if pending or batch or not names:
        raise ValueError("Empty or unfinished Rust test run")
    return names


def test_lines(source):
    # Only remove explicitly test-gated blocks. With rustfmt the matching
    # closing brace is the first one at the same indentation. Do not discard
    # the rest of a file when a production item follows a test module.
    lines = source.splitlines()
    skipped = set()
    for n, attribute in enumerate(lines[:-1]):
        if attribute.strip() not in {"#[cfg(test)]", '#[cfg(feature = "ui-tests")]'}:
            continue
        indent = attribute[:len(attribute) - len(attribute.lstrip())]
        head = lines[n + 1].strip()
        if head == "mod tests {" or (head.startswith("if ") and head.endswith("{")) or (
            head.startswith(("pub(crate) fn ", "fn ")) and not head.endswith(("}", ";"))
        ):
            end = lines.index(indent + "}", n + 2)
            skipped.update(range(n + 1, end + 2))
        elif re.fullmatch(r"\w+: .+,", head):
            skipped.add(n + 2)
    return skipped


def collect(inputs, root):
    sources = {}
    for path in (root / "src").rglob("*"):
        if path.suffix not in {".rs", ".m"}:
            continue
        source = path.read_text()
        # src/lib.rs contains only module declarations and has no LLVM record.
        if path.name == "lib.rs" and all(not s.strip() or re.fullmatch(r"pub mod \w+;", s)
                                         for s in source.splitlines()):
            continue
        sources[path] = (len(source.splitlines()), test_lines(source), {})
    for report in inputs:
        current = None
        for row in report.read_text().splitlines():
            if row.startswith("SF:"):
                # For example, tests/authorization.rs exercises ../src/oauth.rs
                # with a mock HTTP backend. Preserve both sets of hits.
                path = (root / row[3:]).resolve()
                current = sources.get(path)
            elif row == "end_of_record":
                current = None
            elif current is not None and row.startswith("DA:"):
                length, skip, hits = current
                line, count = map(int, row[3:].split(",")[:2])
                if not 1 <= line <= length or count < 0:
                    raise ValueError(f"Invalid coverage record in {path}: {row}")
                if line not in skip:
                    hits[line] = hits.get(line, 0) + count
    missing = [str(path.relative_to(root)) for path, (_, _, hits) in sources.items() if not hits]
    if not sources or missing:
        raise ValueError(f"No line coverage for production sources: {sorted(missing)}")
    return {path.relative_to(root).as_posix(): data[2] for path, data in sorted(sources.items())}


def write_report(files, folder):
    folder.mkdir(parents=True, exist_ok=True)
    summary = {}
    with (folder / "lcov.info").open("w") as output:
        for name, hits in files.items():
            total, covered = len(hits), sum(value > 0 for value in hits.values())
            summary[name] = {"total": total, "covered": covered}
            output.write(f"SF:{name}\n")
            for line, count in sorted(hits.items()):
                output.write(f"DA:{line},{count}\n")
            output.write(f"LF:{total}\nLH:{covered}\nend_of_record\n")
    summary["total"] = {k: sum(s[k] for s in summary.values()) for k in ("total", "covered")}
    for name, stats in summary.items():
        stats["pct"] = round(stats["covered"] * 100 / stats["total"], 4)
        print(f"{name:30} {stats['covered']:5}/{stats['total']:<5} {stats['pct']:8.4f}%")
    (folder / "lines.json").write_text(json.dumps(summary, indent=2) + "\n")
    return summary


def enforce(summary, job_summary=None):
    errors = []
    rows = ["## MailGull 行覆盖率", "", "| 范围 | 已覆盖 / 可执行 | 覆盖率 | 最低要求 | 结果 |",
            "| --- | ---: | ---: | ---: | --- |"]
    for name, floor in [("total", MINIMUM), *((path, CRITICAL_MINIMUM) for path in CRITICAL)]:
        row = summary.get(name, {})
        covered, total = row.get("covered", 0), row.get("total", 0)
        passed = 0 <= covered <= total and total > 0 and covered * 100 >= floor * total
        if not passed:
            errors.append(f"{name} requires at least {floor}% line coverage")
        pct = f"{covered * 100 / total:.4f}%" if total else "缺少记录"
        label = "全部源码" if name == "total" else f"`{name}`"
        rows.append(f"| {label} | {covered} / {total} | {pct} | {floor}% | {'通过' if passed else '失败'} |")
    if job_summary:
        with Path(job_summary).open("a") as report:
            report.write("\n".join(rows) + "\n")
    if errors:
        raise SystemExit("\n".join(errors))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reports", nargs="+", type=Path)
    parser.add_argument("--output", type=Path, default=ROOT / "reports/coverage")
    args = parser.parse_args()
    enforce(write_report(collect(args.reports, ROOT), args.output), os.environ.get("GITHUB_STEP_SUMMARY"))
