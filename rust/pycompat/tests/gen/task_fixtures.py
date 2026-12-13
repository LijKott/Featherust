import json, os, sys
base = sys.argv[1]
J = os.path.join(base, "journals")
H = os.path.join(base, "homes")
os.makedirs(J, exist_ok=True)

def w(path, lines, raw_tail=None, mode="w"):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8") as f:
        for l in lines:
            f.write((l if isinstance(l, str) else json.dumps(l, separators=(",", ":"), ensure_ascii=False)) + "\n")
        if raw_tail is not None:
            f.write(raw_tail)

def header(sid, ts, cwd="/home/op/work/weightless"):
    return {"type": "session", "version": 3, "id": sid, "timestamp": ts, "cwd": cwd}

def user(mid, parent, ts, text):
    return {"type": "message", "id": mid, "parentId": parent, "timestamp": ts,
            "message": {"role": "user", "content": [{"type": "text", "text": text}]}}

def asst(mid, parent, ts, inp, out, cr=0, cw=0, total=None, model="glm53-flash-tp4", stop="toolUse", extra=None):
    usage = {"input": inp, "output": out, "cacheRead": cr, "cacheWrite": cw,
             "totalTokens": inp + out + cr + cw if total is None else total,
             "cost": {"input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0, "total": 0}}
    if extra:
        usage.update(extra)
    return {"type": "message", "id": mid, "parentId": parent, "timestamp": ts,
            "message": {"role": "assistant", "content": [{"type": "text", "text": "ok"}],
                        "api": "openai-completions", "provider": "weightless", "model": model,
                        "usage": usage, "stopReason": stop}}

def tool(mid, parent, ts, name="bash"):
    return {"type": "message", "id": mid, "parentId": parent, "timestamp": ts,
            "message": {"role": "toolResult", "toolCallId": "call_" + mid, "toolName": name,
                        "content": [{"type": "text", "text": "exit 0"}], "isError": False}}

def realistic(sid, day, start_h, turns, base_ctx=18000, model="glm53-flash-tp4"):
    out = [header(sid, f"{day}T{start_h:02d}:00:00.412Z"),
           {"type": "model_change", "id": "m0", "timestamp": f"{day}T{start_h:02d}:00:00.415Z", "provider": "weightless", "modelId": model},
           user("u1", None, f"{day}T{start_h:02d}:00:03.020Z", "run the smoke suite against the tp4 lane and fix what fails")]
    ctx = base_ctx; parent = "u1"
    for i in range(turns):
        m = i * 3 + 1
        ts = f"{day}T{start_h + (m // 60):02d}:{m % 60:02d}:{(i * 17) % 60:02d}.{(i * 137) % 1000:03d}Z"
        inp = 1200 + (i * 731) % 4000
        outp = 180 + (i * 97) % 900
        cr = ctx - inp if ctx > inp else 0
        ctx = ctx + outp + 350
        out.append(asst(f"a{i}", parent, ts, inp, outp, cr, (i % 3 == 0) * 2048, total=ctx, model=model))
        out.append(tool(f"t{i}", f"a{i}", ts.replace("Z", "").rsplit(".", 1)[0] + ".900Z"))
        parent = f"t{i}"
    return out

# explicit-path journals
w(f"{J}/basic.jsonl", realistic("0199c3f2-7b1e-7a10-9e1f-3c2d4b5a6e01", "2026-10-08", 16, 12))
w(f"{J}/partial-tail.jsonl", realistic("0199c3f2-7b1e-7a10-9e1f-3c2d4b5a6e02", "2026-10-08", 9, 4),
  raw_tail='{"type":"message","id":"truncated')
w(f"{J}/no-usage.jsonl", [header("0199c3f2-0000-7a10-9e1f-000000000003", "2026-10-08T16:00:00Z"),
                          user("u1", None, "2026-10-08T16:00:01Z", "hello"),
                          {"type": "message", "id": "a1", "timestamp": "2026-10-08T16:00:02Z",
                           "message": {"role": "assistant", "content": [], "usage": {}}},
                          {"type": "message", "id": "a2", "timestamp": "2026-10-08T16:00:03Z",
                           "message": {"role": "assistant", "content": [], "usage": None}},
                          {"type": "message", "id": "a3", "timestamp": "2026-10-08T16:00:04Z",
                           "message": {"role": "assistant", "content": []}}])
w(f"{J}/empty.jsonl", [])
# long: multi-day, large numbers (M and B suffixes), context above the window
w(f"{J}/long.jsonl", [header("0199c3f2-0000-7a10-9e1f-000000000004", "2026-10-06T08:15:30.250Z"),
                      asst("a1", None, "2026-10-06T08:16:00Z", 999_950, 49_950, 1_234_567_890, 999_999),
                      asst("a2", "a1", "2026-10-07T23:59:59.999999Z", 1_000_000, 50, 2_500_000_000, 1, total=1_310_720),
                      asst("a3", "a2", "2026-10-08T11:20:45.5Z", 950, 999, 0, 0, total=1_099_999)])
# timezone offsets, other separators, micro/milli fractions, invalid stamps mixed in
w(f"{J}/offsets.jsonl", [
    {"type": "session", "timestamp": "2026-10-08T18:00:00+02:00"},
    asst("a1", None, "2026-10-08T16:00:30.5+00:00", 10, 1, total=11),
    {"type": "note", "timestamp": "not a time"},
    {"type": "note", "timestamp": 1759939200},
    {"type": "note", "timestamp": None},
    {"type": "note"},
    asst("a2", "a1", "2026-10-08 12:01:00-04:00", 20, 2, total=33),
    asst("a3", "a2", "20261008T160230Z", 30, 3, total=66),
    asst("a4", "a3", "2026-W41-4T16:03:00.123456789+0000", 40, 4, total=110),
])
w(f"{J}/zero-duration.jsonl", [asst("a1", None, "2026-10-08T16:00:00Z", 5, 1, total=6),
                               asst("a2", "a1", "2026-10-08T16:00:00Z", 7, 2, total=15)])
w(f"{J}/single-call.jsonl", [asst("a1", None, "2026-10-08T16:00:00.000Z", 512, 64, 0, 0, total=576)])
w(f"{J}/negative-duration.jsonl", [asst("a1", None, "2026-10-08T16:00:00Z", 5, 1, total=6),
                                   asst("a2", "a1", "2026-10-08T15:58:29.250Z", 7, 2, total=15)])
w(f"{J}/sub-second.jsonl", [asst("a1", None, "2026-10-08T16:00:00.250Z", 5, 1, total=6),
                            asst("a2", "a1", "2026-10-08T16:00:00.750Z", 7, 2, total=15)])
w(f"{J}/no-timestamps.jsonl", [{"type": "message", "message": {"role": "assistant", "usage": {"input": 3, "output": 4, "totalTokens": 7}}},
                               {"type": "message", "message": {"role": "assistant", "usage": {"input": 1500, "output": 2}}}])
w(f"{J}/float-usage.jsonl", [asst("a1", None, "2026-10-08T16:00:00Z", 1499.5, 949.99, 0.5, 2.5, total=524288.0),
                             asst("a2", "a1", "2026-10-08T16:00:10Z", 0.25, 0.5, 1e9, 0, total=1572864)])
w(f"{J}/rounding.jsonl", [asst("a1", None, "2026-10-08T16:00:00Z", 1050, 1250, 2500, 999_949, total=5243),
                          asst("a2", "a1", "2026-10-08T16:00:01Z", 0, 0, 0, 0, total=15729)])
w(f"{J}/midnight.jsonl", [asst("a1", None, "2026-10-08T24:00:00Z", 1, 1, total=2),
                          asst("a2", "a1", "2026-10-09T00:00:01+00:00", 1, 1, total=4)])
with open(f"{J}/invalid-utf8.jsonl", "wb") as f:
    f.write(json.dumps(asst("a1", None, "2026-10-08T16:00:00Z", 10, 2, total=12)).encode() + b"\n")
    f.write(b'{"type":"message","timestamp":"2026-10-08T16:05:00Z","message":{"role":"user","content":"caf\xe9 \xff"}}\n')
    f.write(b'\xfe\xfe not json\n\n')
    f.write(json.dumps(asst("a2", "a1", "2026-10-08T16:07:00Z", 20, 4, total=36)).encode() + b"\n")

# homes for the default (no SESSION) and --all modes
w(f"{H}/one/.omp/agent/sessions/--home-op-work-weightless--/0199c3f2-7b1e-7a10-9e1f-3c2d4b5a6e01.jsonl",
  realistic("0199c3f2-7b1e-7a10-9e1f-3c2d4b5a6e01", "2026-10-08", 16, 6))
# multi: one candidate session; everything else must not match the glob
w(f"{H}/multi/.omp/agent/sessions/--home-op-work-weightless--/0199c400-1111-7a10-9e1f-000000000001.jsonl",
  realistic("0199c400-1111-7a10-9e1f-000000000001", "2026-10-09", 10, 3, model="qwen38"))
w(f"{H}/multi/.omp/agent/sessions/--home-op-work-weightless--/.0199c400-hidden.jsonl",
  realistic("hidden", "2026-10-09", 11, 2))
w(f"{H}/multi/.omp/agent/sessions/--home-op-work-weightless--/notes.json", [{"x": 1}])
w(f"{H}/multi/.omp/agent/sessions/.trash/0199c400-old.jsonl", realistic("old", "2026-10-01", 9, 2))
w(f"{H}/multi/.omp/agent/sessions/top-level.jsonl", realistic("top", "2026-10-01", 9, 2))
w(f"{H}/multi/.omp/agent/sessions/--home-op-work-weightless--/sub/deeper.jsonl", realistic("deep", "2026-10-01", 9, 2))
# all-mixed: several candidates; only one has usage, so --all output does not depend on mtime order
w(f"{H}/all-mixed/.omp/agent/sessions/--home-op-work-a--/0199c500-aaaa-7a10-9e1f-000000000001.jsonl",
  realistic("0199c500-aaaa-7a10-9e1f-000000000001", "2026-10-10", 7, 5))
w(f"{H}/all-mixed/.omp/agent/sessions/--home-op-work-b--/0199c500-bbbb-7a10-9e1f-000000000002.jsonl",
  [header("b", "2026-10-10T08:00:00Z"), user("u1", None, "2026-10-10T08:00:01Z", "hi")])
w(f"{H}/all-mixed/.omp/agent/sessions/--home-op-work-b--/0199c500-cccc-7a10-9e1f-000000000003.jsonl", [], raw_tail='{"partial')
# nousage: the only session has no usage
w(f"{H}/nousage/.omp/agent/sessions/--home-op-work-c--/0199c600-0000-7a10-9e1f-000000000001.jsonl",
  [header("n", "2026-10-11T08:00:00Z"), user("u1", None, "2026-10-11T08:00:01Z", "hi")])
# nosessions: the sessions folder exists but holds no journal
w(f"{H}/nosessions/.omp/agent/sessions/--home-op-work-d--/README.txt", ["no journals here"])
