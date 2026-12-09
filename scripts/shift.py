#!/usr/bin/env python3
"""Overnight shift supervisor for the Claudarium build (development tool, not part of the app).

One instance (flock), bounded retries, hard deadline. It never takes over while the
desktop session is still writing its transcript, never switches account or model to get
round a limit, and never skips Claude Code's permission system.

  shift.py start [--until HH:MM]   run in the background (systemd --user transient unit)
  shift.py run   [--until HH:MM]   run in the foreground
  shift.py status | stop | dry-run
  shift.py checkpoint --milestone M [--status in_progress|complete] [--next "..."]
"""
import argparse, datetime as dt, fcntl, json, os, random, signal, subprocess, sys, time, uuid
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
STATE = Path(os.environ.get("CLAUDARIUM_SHIFT_STATE", ROOT / ".claudarium-dev"))
UNIT = "claudarium-shift"
IDLE_TAKEOVER = 20 * 60      # desktop transcript must be silent this long
RESET_BUFFER = 120           # seconds after the reported reset
MAX_TRANSIENT, MAX_CRASH, MAX_UNKNOWN, MAX_RUNS = 6, 3, 2, 12
ALLOWED = ["Read", "Edit", "Write", "Glob", "Grep", "Bash(cargo *)", "Bash(git status *)",
           "Bash(git diff *)", "Bash(git log *)", "Bash(git add *)", "Bash(git commit *)",
           "Bash(ls *)", "Bash(scripts/shift.py checkpoint *)", "Bash(scripts/shot.sh *)",
           "Bash(target/release/claudarium status)", "Bash(target/release/claudarium stop *)"]
DENIED = ["Bash(git push *)", "Bash(sudo *)", "Bash(cargo publish *)", "Bash(cargo login *)"]
PROMPT = ("You are continuing the unattended Claudarium build in this repository after an interruption. "
          "Read .claudarium-dev/checkpoint.json, docs/build/PROGRESS.md, docs/build/PLAN.md and docs/ARCHITECTURE.md, check git status, "
          "then do the next unfinished item, test it and commit locally. Never push. If a command is denied, "
          "record it in docs/build/PROGRESS.md and do something else. Update the checkpoint with scripts/shift.py "
          "checkpoint at each milestone, and set --status complete only when the plan is really finished.")


def atomic(path, data):
    tmp = path.with_suffix(".tmp")
    tmp.write_text(json.dumps(data, indent=2, ensure_ascii=False))
    os.chmod(tmp, 0o600)
    os.replace(tmp, path)


def load(name):
    try:
        return json.loads((STATE / name).read_text())
    except (OSError, ValueError):
        return {}


def classify(events, code, stopped=False):
    """Map a finished worker run to (kind, reset_epoch). Structured stream-json fields only."""
    if stopped:
        return "stopped", None
    result = next((e for e in reversed(events) if e.get("type") == "result"), None)
    limit = next((e.get("rate_limit_info") or {} for e in reversed(events)
                  if e.get("type") == "rate_limit_event"), {})
    if result and not result.get("is_error"):
        return "ok", None
    err = {e.get("error") for e in events if e.get("type") == "assistant" and e.get("error")}
    status = (result or {}).get("api_error_status")
    if limit.get("status") == "rejected":
        return "limit", limit.get("resetsAt")
    if status in (401, 403) or err & {"authentication_failed", "billing_error", "oauth_org_not_allowed"}:
        return "auth", None
    if status == 429 or "rate_limit" in err:
        return "limit", limit.get("resetsAt")
    if (status or 0) >= 500 or err & {"server_error", "overloaded"}:
        return "transient", None
    return ("unknown" if result else "crash"), None


class Shift:
    def __init__(self, deadline, clock=time.time, sleep=time.sleep, launch=None, rng=random.random):
        self.deadline, self.clock, self.sleep = deadline, clock, sleep
        self.launch, self.rng = launch or self.real_launch, rng
        self.stopping, self.child = False, None

    def log(self, msg):
        line = f"{dt.datetime.fromtimestamp(self.clock()):%F %T} {msg}"
        print(line, flush=True)
        p = STATE / "logs" / "shift.log"
        if p.exists() and p.stat().st_size > 1_000_000:
            os.replace(p, p.with_suffix(".log.1"))
        with p.open("a") as f:
            f.write(line + "\n")

    def save(self, **kw):
        atomic(STATE / "shift.json", {**load("shift.json"), "pid": os.getpid(),
               "deadline": self.deadline, "updated": self.clock(), **kw})

    def stop(self, *_):
        self.stopping = True
        if self.child and self.child.poll() is None:
            self.child.terminate()

    def wait(self, until):
        while not self.stopping and self.clock() < min(until, self.deadline):
            if load("checkpoint.json").get("status") == "complete":
                return
            self.sleep(min(30, max(1, until - self.clock())))

    def owner_idle(self):
        t = load("checkpoint.json").get("desktop_transcript")
        try:
            newest = max([os.stat(t).st_mtime] + [p.stat().st_mtime for p in Path(t).with_suffix("").rglob("*.jsonl")])
            return self.clock() - newest
        except (OSError, TypeError):
            return float("inf")

    def real_launch(self, session, resume):
        env = {k: v for k, v in os.environ.items() if not k.startswith(("CLAUDE", "ANTHROPIC"))}
        cmd = ["claude", "-p", "--output-format", "stream-json", "--verbose", "--model", "opus",
               "--effort", "high", "--permission-mode", "acceptEdits", "--permission-prompts", "none",
               "--strict-mcp-config", "--allowedTools", *ALLOWED, "--disallowedTools", *DENIED,
               *(["--resume", session] if resume else ["--session-id", session])]
        log = STATE / "logs" / f"worker-{int(self.clock())}.jsonl"
        events = []
        with open(log, "w", opener=lambda p, f: os.open(p, f, 0o600)) as out:
            self.child = subprocess.Popen(cmd, cwd=ROOT, env=env, stdin=subprocess.PIPE,
                                          stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
            signal.signal(signal.SIGALRM, lambda *_: self.child.terminate())
            signal.alarm(max(1, int(self.deadline - self.clock())))
            self.child.stdin.write(PROMPT)
            self.child.stdin.close()
            for line in self.child.stdout:
                out.write(line)
                try:
                    e = json.loads(line)
                except ValueError:
                    continue
                if isinstance(e, dict) and (e.get("type") in ("result", "rate_limit_event") or e.get("error")):
                    events.append(e)
            code = self.child.wait()
            signal.alarm(0)
        return events, code

    def run(self):
        n = {"transient": 0, "crash": 0, "unknown": 0, "blind": 0}
        runs, session, resume, reason = 0, str(uuid.uuid4()), False, "deadline"
        self.log(f"supervisor up, deadline {dt.datetime.fromtimestamp(self.deadline):%F %T}")
        while True:
            cp = load("checkpoint.json")
            if cp.get("status") == "complete":
                reason = "complete"; break
            if self.stopping:
                reason = "stopped"; break
            if self.clock() >= self.deadline:
                break
            idle, eligible = self.owner_idle(), cp.get("not_before") or 0
            if idle < IDLE_TAKEOVER or self.clock() < eligible:
                self.save(state="watching", next_check=self.clock() + 60)
                self.wait(self.clock() + 60); continue
            if runs >= MAX_RUNS:
                reason = "run budget used"; break
            runs += 1
            self.log(f"worker run {runs}: session {session} {'resume' if resume else 'new, from checkpoint'}")
            self.save(state="working", session=session, runs=runs)
            events, code = self.launch(session, resume)
            kind, reset = classify(events, code, self.stopping)
            resume = resume or bool(events)
            self.log(f"worker ended: {kind} (exit {code})")
            if kind == "ok":
                n.update(transient=0, crash=0, unknown=0, blind=0); delay = 60
            elif kind == "limit":
                if reset and reset > self.clock():
                    delay = reset - self.clock() + RESET_BUFFER
                else:
                    delay = min(900 * 2 ** n["blind"], 7200); n["blind"] += 1
            elif kind in ("transient", "crash", "unknown"):
                n[kind] += 1
                if n[kind] >= {"transient": MAX_TRANSIENT, "crash": MAX_CRASH, "unknown": MAX_UNKNOWN}[kind]:
                    reason = f"{kind} retry budget used"; break
                delay = min(60 * 2 ** n[kind], 1800) * (1 + self.rng() / 4)
            else:
                reason = kind; break
            nxt = self.clock() + delay
            self.save(state="waiting:" + kind, next_check=nxt)
            self.wait(nxt)
        self.log(f"supervisor exit: {reason}")
        self.save(state="exited", reason=reason)
        return reason


def deadline(hhmm):
    h, m = map(int, hhmm.split(":"))
    now = dt.datetime.now()
    t = now.replace(hour=h, minute=m, second=0, microsecond=0)
    return (t if t > now else t + dt.timedelta(days=1)).timestamp()


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("cmd", choices=["start", "run", "status", "stop", "dry-run", "checkpoint"])
    ap.add_argument("--until", default="09:30")
    ap.add_argument("--milestone"); ap.add_argument("--next")
    ap.add_argument("--status", choices=["in_progress", "complete"], default="in_progress")
    ap.add_argument("--not-before", type=float); ap.add_argument("--transcript")
    a = ap.parse_args()
    (STATE / "logs").mkdir(parents=True, exist_ok=True)
    if a.cmd == "checkpoint":
        cp = load("checkpoint.json")
        head = subprocess.run(["git", "rev-parse", "--short", "HEAD"], cwd=ROOT, capture_output=True, text=True)
        cp.update(schema=1, task="claudarium-overnight", cwd=str(ROOT), status=a.status, updated=time.time(),
                  commit=head.stdout.strip() if head.returncode == 0 else None)
        for k, v in dict(milestone=a.milestone, next=a.next, not_before=a.not_before, desktop_transcript=a.transcript).items():
            if v is not None:
                cp[k] = v
        atomic(STATE / "checkpoint.json", cp)
    elif a.cmd == "start":
        # The idle inhibitor lives exactly as long as the unit; manual sleep and lid close still work.
        sys.exit(subprocess.call(["systemd-run", "--user", "--collect", f"--unit={UNIT}", f"--setenv=PATH={os.environ['PATH']}",
            "systemd-inhibit", "--what=idle", "--who=claudarium-shift", "--why=overnight build", sys.executable, str(Path(__file__).resolve()), "run", "--until", a.until]))
    elif a.cmd == "stop":
        sys.exit(subprocess.call(["systemctl", "--user", "stop", UNIT]))
    elif a.cmd == "run":
        lock = open(STATE / "shift.lock", "w")
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            sys.exit("another supervisor already holds the lock")
        s = Shift(deadline(a.until))
        signal.signal(signal.SIGTERM, s.stop); signal.signal(signal.SIGINT, s.stop)
        s.run()
    else:
        s = Shift(deadline(a.until))
        print("unit:", subprocess.run(["systemctl", "--user", "is-active", UNIT], capture_output=True, text=True).stdout.strip())
        print("checkpoint:", json.dumps(load("checkpoint.json"), indent=2))
        print("supervisor:", json.dumps(load("shift.json"), indent=2))
        print(f"desktop session silent for {s.owner_idle():.0f}s (takeover after {IDLE_TAKEOVER}s)")
        if a.cmd == "dry-run":
            print("would allow:", ALLOWED, "\nwould deny:", DENIED)


if __name__ == "__main__":
    main()
