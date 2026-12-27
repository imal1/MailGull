"""Pair each MailSearch interval with this process's own Metal completion event."""
import math
from xml.etree import ElementTree as ET


def rows(file):
    events = ET.parse(file)
    refs = {node.attrib["id"]: node for node in events.iter() if "id" in node.attrib}

    def deref(node):
        return refs.get(node.get("ref"), node) if node is not None else None

    for row in events.iter("row"):
        fields = {}
        # When an Instruments schema repeats a type, the first instance is
        # the client buffer ID / commit timestamp / client frame number.
        for node in row:
            fields.setdefault(node.tag, deref(node).text)
        process = deref(row.find("process"))
        if process is not None:
            pid = deref(process.find("pid"))
            if pid is not None:
                fields["pid"] = pid.text
        yield fields


def stats(times):
    values = sorted(times)
    return dict(n=len(values), p50=values[math.ceil(len(values)*0.50)-1],
                p95=values[math.ceil(len(values)*0.95)-1],
                p99=values[math.ceil(len(values)*0.99)-1], max=values[-1])


def search_intervals(file, pid):
    spans = {}
    # The benchmark has a single in-flight query. ID 1 paints the initial inbox.
    ids = range(2, 317)
    for item in rows(file):
        if (item.get("pid") != str(pid) or item.get("signpost-name") != "MailSearch"
                or item.get("subsystem") != "app.mailgull.mac"):
            continue
        uid = int(item["os-signpost-identifier"])
        if uid not in ids:
            continue
        event = item["event-type"]
        times = spans.setdefault(uid, {})
        # Instruments can export the same signpost through multiple recording tables.
        if event in times and times[event] != int(item["event-time"]):
            raise ValueError(f"Conflicting timestamp for MailSearch {uid}")
        times[event] = int(item["event-time"])
    if set(spans) != set(ids) or any(set(pair) != {"Begin","End"} for pair in spans.values()):
        raise ValueError("Expected intervals for all 15 first and 300 warm searches")

    submitted = {}
    key = "metal-command-buffer-id"
    for item in rows(file.with_name("metal-application-command-buffer-submissions.xml")):
        if item.get("pid") != str(pid):
            continue
        if item[key] in submitted:
            raise ValueError("Duplicate submission ID")
        submitted[item[key]] = int(item["start-time"])
    # The application submissions table can lose rows under load. The
    # frame assignment table independently provides creation time, commit,
    # buffer ID, process and frame ordinal. Require all of these to agree.
    frames = {}
    for item in rows(file.with_name("metal-command-buffer-frame-assignment.xml")):
        if item.get("pid") != str(pid):
            continue
        bid = item[key]
        issued, commit = int(item["start-time"]), int(item["uint64"])
        if bid in frames or (bid in submitted and submitted[bid] != issued):
            raise ValueError("Conflicting Metal submission and frame tables")
        frames[bid] = (issued, commit, int(item["uint32"]))
    if not submitted or not frames:
        raise ValueError("Missing app-specific Metal recording tables")
    # These two tables can include other processes. Filter by the Metal ID, not time alone.
    completed = {}
    for item in rows(file.with_name("metal-command-buffer-completed.xml")):
        if item[key] in frames:
            if item[key] in completed:
                raise ValueError("Duplicate Metal completion ID")
            completed[item[key]] = int(item["start-time"])
    errors = sum(item[key] in frames or item[key] in submitted
                 for item in rows(file.with_name("metal-command-buffer-error.xml")))
    cpu_ms, gpu_ms = [], []
    late, previous_end = 0, 0
    for uid in ids:
        start, end = spans[uid]["Begin"], spans[uid]["End"]
        if start < previous_end or end <= start:
            raise ValueError(f"Unexpected overlapping MailSearch interval {uid}")
        previous_end = end
        buffers = [bid for bid, (stamp, _, _) in frames.items() if start <= stamp < end]
        if len(buffers) != 1 or buffers[0] not in completed:
            raise ValueError(f"Missing or ambiguous Metal command for MailSearch {uid}")
        bid = buffers[0]
        creation, commit, ordinal = frames[bid]
        if ordinal != uid or not creation <= commit <= completed[bid]:
            raise ValueError(f"Incorrect Metal frame or order for MailSearch {uid}")
        late += completed[bid] > end
        cpu_ms.append((end-start)/1_000_000)
        gpu_ms.append((completed[bid]-start)/1_000_000)

    def result(values):
        return {"unit":"ms", "first":stats(values[:15]), "warm":stats(values[15:]),
                "first_samples":values[:15], "samples":values[15:]}

    gpu = dict(result(gpu_ms), matched=len(gpu_ms), submissions=len(submitted),
               frame_assignments=len(frames), missing_submission_rows=len(frames.keys()-submitted.keys()),
               matched_submissions=len(frames.keys() & submitted.keys()),
               completions=len(completed), errors=errors, completed_after_readback=late)
    return dict(result(cpu_ms), gpu=gpu)
