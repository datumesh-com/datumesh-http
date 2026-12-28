#!/usr/bin/env python3
"""mesh_ab.py <rows> <rounds> <mode: control|real> <bin_without> <bin_with>
The datumesh-mesh binary built without and with mimalloc, against the same PostgreSQL service, A B B A for <rounds> rounds.
control: the build without against a copy of itself (the measurement must show no difference); real: without (A) against with (B).
Every run starts the mesh on a fresh copy of one prepared database (CREATE DATABASE .. TEMPLATE), so no run finds figures kept by another.
Processor seconds of the mesh process from /proc/<pid>/stat, memory from VmHWM and VmRSS, the load phases: (a) cold computed figures,
(b) hot cells, (c) pages of slices, (d) batches, (e) several connections at once; the answers of every run must equal."""
import http.client, json, os, shutil, statistics as st, subprocess, sys, tempfile, threading, time, urllib.parse
ROWS, ROUNDS, MODE, BIN_A, BIN_B = int(sys.argv[1]), int(sys.argv[2]), sys.argv[3], os.path.abspath(sys.argv[4]), os.path.abspath(sys.argv[5])
HERE = os.path.dirname(os.path.abspath(__file__)); W = tempfile.mkdtemp(prefix="meshab")
HOST = "alloc.example"; PORT = 18080; TICK = os.sysconf("SC_CLK_TCK")
PGU = "postgres://postgres:postgres@localhost:5432/"
os.environ["PGPASSWORD"] = "postgres"
def sh(*a, **k): return subprocess.run(a, check=True, **k)
def psql(sql): sh("psql", "-h", "localhost", "-U", "postgres", "-qAt", "-c", sql)
KEY = os.path.join(W, "mesh.key")
def env(db, extra=None):
    e = dict(os.environ, DATABASE_URL=PGU + db, DATUMESH_HOST=HOST, DATUMESH_KEY_FILE=KEY, DATUMESH_LISTEN=f"127.0.0.1:{PORT}",
             DATUMESH_RATE_LIMITS="false", DATUMESH_BUDGET_MS="600000", DATUMESH_PUBLISH_DOMAINS="", DATUMESH_LOG_FORMAT="text", RUST_LOG="warn",
             DATUMESH_POOL_SIZE="8", DATUMESH_PROBE_UNCHECKED="1")
    for k in ("INDEX", "CATALOG", "FIND", "SERIES"): e[f"DATUMESH_{k}_FIRST_BUILD_DELAY_SECS"] = "1000000"
    e["DATUMESH_LISTING_FIRST_DELAY_SECS"] = "1000000"
    e.update(extra or {}); return e
# ---- the prepared database
psql("DROP DATABASE IF EXISTS base WITH (FORCE)"); psql("CREATE DATABASE base")
sh(BIN_A, "migrate", env=env("base"))
sh(BIN_A, "keygen", "--out", KEY, "--publish", "--valid-from", "2026-01-01T00:00:00.000000Z", env=env("base"))
d = os.path.join(W, "d"); sh(sys.executable, os.path.join(HERE, "mk.py"), str(ROWS), "plain", d, HOST, stdout=subprocess.DEVNULL)
for f in ("classes", "cells"):
    t = time.time(); sh(BIN_A, "publish-stored", os.path.join(d, f + ".jsonl"), env=env("base")); print("published", f, round(time.time() - t, 1), "s", flush=True)
# ---- the load
def conn(): return http.client.HTTPConnection("127.0.0.1", PORT, timeout=900)
def get(c, path):
    c.request("GET", path); r = c.getresponse(); b = r.read(); return r.status, b
def post(c, path, body):
    c.request("POST", path, body=body, headers={"content-type": "application/json"}); r = c.getresponse(); b = r.read(); return r.status, b
def value(b):
    j = json.loads(b); r = j.get("receipt") or j
    if "value" not in r: raise SystemExit("no value in: " + b[:600].decode())
    return json.dumps(r["value"], sort_keys=True)
def ok(code, b, what):
    if code != 200: raise SystemExit(f"{what}: {code} {b[:600].decode()}")
DAYS = [f"2025-{m:02}-{d_:02}" for m in range(1, 13) for d_ in (10, 28)]
def cold(ans):
    c = conn()
    for i, acc in enumerate(("1200", "1210")):
        for q in range(6):
            a, b = DAYS[q * 4], DAYS[q * 4 + 3]
            p = f"/cell/{HOST}/acc/lowest?account={acc}&from={a}&to={b}"
            code, body = get(c, p); ok(code, body, p); ans[p] = value(body)
def hot(ans):
    def w(n):
        c = conn()
        for i in range(1000):
            p = f"/cell/{HOST}/row/net?id=R{(i % 20) + 1:05}"
            code, body = get(c, p); ok(code, body, p)
            if i < 20 and n == 0: ans[p] = value(body)
    ts = [threading.Thread(target=w, args=(n,)) for n in range(4)]
    [t.start() for t in ts]; [t.join() for t in ts]
def slices(ans):
    c = conn(); n = 0
    for rep in range(3):
        for m in ("net", "account"):
            p = f"/slice/{HOST}/row/{m}?id=*&limit=500"
            while p:
                code, body = get(c, p); ok(code, body, p); j = json.loads(body); n += len(j["members"])
                nx = j.get("next"); p = nx[nx.index("/slice/"):] if nx else None
    ans["slice members read"] = str(n)
def batch(ans):
    c = conn(); out = []
    for k in range(20):
        calls = [f"{HOST}/acc/bal?account={a}&as_at={DAYS[(k + i) % len(DAYS)]}" for i in range(25) for a in ("1200", "1210")]
        code, body = post(c, "/cells", json.dumps(calls)); ok(code, body, "POST /cells")
        for it in json.loads(body): out.append(value(json.dumps(it["envelope"])))
    ans["batch"] = str(hash(tuple(out[:50])) if False else json.dumps(out[:50]))
def many(ans):
    def w(n):
        c = conn()
        for i in range(150):
            k = (n * 37 + i) % 24
            for p in (f"/cell/{HOST}/acc/bal?account=1200&as_at={DAYS[k]}", f"/cell/{HOST}/row/net?id=R{(i % 200) + 1:05}",
                      f"/slice/{HOST}/row/net?id=*&limit=100" if i % 10 == 0 else f"/cell/{HOST}/acc/caption?account=1100"):
                code, body = get(c, p); ok(code, body, p)
    ts = [threading.Thread(target=w, args=(n,)) for n in range(6)]
    [t.start() for t in ts]; [t.join() for t in ts]
ALL = [(__import__("datetime").date(2025, 1, 1) + __import__("datetime").timedelta(i)).isoformat() for i in range(729)]
def longer(ans):
    # a longer load, four connections: forty different cold figures and twelve hundred single balances of different days (memory after)
    def w(n):
        c = conn()
        for i in range(10):
            a = ALL[(n * 10 + i) * 13 % 640]; b = ALL[((n * 10 + i) * 13 % 640) + 60]
            p = f"/cell/{HOST}/acc/lowest?account=1210&from={a}&to={b}"; code, body = get(c, p); ok(code, body, p)
        for i in range(300):
            p = f"/cell/{HOST}/acc/bal?account={'1200' if i % 2 else '1210'}&as_at={ALL[(n * 300 + i) % 729]}"; code, body = get(c, p); ok(code, body, p)
    ts = [threading.Thread(target=w, args=(n,)) for n in range(4)]
    [t.start() for t in ts]; [t.join() for t in ts]
PHASES = [("a cold figures", cold), ("b hot cells", hot), ("c slice pages", slices), ("d batches", batch), ("e six connections", many), ("f longer load", longer)]
def cpu(pid):
    f = open(f"/proc/{pid}/stat").read().rsplit(")", 1)[1].split(); return (int(f[11]) + int(f[12])) / TICK
def mem(pid):
    r = {}
    for l in open(f"/proc/{pid}/status"):
        if l.startswith(("VmHWM", "VmRSS")): r[l.split(":")[0]] = int(l.split()[1]) / 1024
    return r
n_run = [0]
def one(binary):
    n_run[0] += 1; db = f"run{n_run[0]}"; psql(f"CREATE DATABASE {db} TEMPLATE base")
    p = subprocess.Popen([binary], env=env(db), stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    try:
        for _ in range(300):
            try:
                c = conn(); code, _b = get(c, "/health")
                if code == 200: break
            except OSError: time.sleep(0.2)
        else: raise SystemExit("the mesh did not start")
        time.sleep(1); r = {}; ans = {}; start = cpu(p.pid); r["startup"] = start
        for name, f in PHASES:
            t = cpu(p.pid); f(ans); r[name] = cpu(p.pid) - t
        m = mem(p.pid); r["HWM MB"] = m["VmHWM"]; r["RSS MB after"] = m["VmRSS"]; r["total"] = sum(r[n] for n, _ in PHASES)
        return r, ans
    finally:
        p.terminate()
        try: p.wait(30)
        except Exception: p.kill()
        psql(f"DROP DATABASE IF EXISTS {db} WITH (FORCE)")
copy_b = os.path.join(W, "copy-of-A"); shutil.copy(BIN_A, copy_b)
a_bin, b_bin = (BIN_A, copy_b) if MODE == "control" else (BIN_A, BIN_B)
prog = {"A": a_bin, "B": b_bin}; runs = {"A": [], "B": []}; first = None
for rnd in range(ROUNDS):
    for k in "ABBA":
        r, ans = one(prog[k]); runs[k].append(r)
        if first is None: first = ans
        assert ans == first, ("the answers differ", k, {x: (ans.get(x), first.get(x)) for x in ans if ans.get(x) != first.get(x)})
        print(f"{MODE} round {rnd+1} {k}: " + "  ".join(f"{n.split()[0]} {r[n]:.2f}" for n, _ in PHASES) + f"  total {r['total']:.2f} s  HWM {r['HWM MB']:.0f} MB  RSS after {r['RSS MB after']:.0f} MB", flush=True)
print(f"\nRESULT {MODE}: rows {ROWS}, rounds {ROUNDS} (A B B A), answers equal in every run")
def line(name, key):
    a = [x[key] for x in runs["A"]]; b = [x[key] for x in runs["B"]]
    sp = max(max(a) - min(a), max(b) - min(b)); diff = st.mean(b) - st.mean(a)
    touch = not (max(b) < min(a) or max(a) < min(b))
    print(f"RESULT {MODE} | {name:20} | A mean {st.mean(a):8.2f} ({min(a):.2f} to {max(a):.2f}) | B mean {st.mean(b):8.2f} ({min(b):.2f} to {max(b):.2f}) | "
          f"B-A {diff:+.2f} ({100*diff/st.mean(a) if st.mean(a) else 0:+.1f} %) | spread {sp:.2f} | ranges {'touch' if touch else 'do not touch'} | diff/spread {abs(diff)/sp if sp else 0:.1f}")
for n, _ in PHASES: line(n, n)
for k in ("total", "startup", "HWM MB", "RSS MB after"): line(k, k)
