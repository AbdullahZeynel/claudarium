"""Opt-in check against the real Claude Code. Spends no tokens: nothing is sent to Claude.

    CLAUDARIUM_REAL=~/some/already-trusted/project python3 tests/real_claude.py

The folder must already be trusted in Claude Code; the script stops if the trust question shows.
It turns a skill off for the session, restarts Claude with --continue from the window, and checks
the settings file, the event log, the new process and the Processes panel. App state goes to a temp dir.
"""
import json, os, re, subprocess, sys, tempfile, time
from pathlib import Path
sys.path.insert(0, str(Path(__file__).parent))
from test_window import BIN, Window

D = os.environ.get("CLAUDARIUM_REAL")
if not D: sys.exit("set CLAUDARIUM_REAL to an already trusted project folder")
D = str(Path(D).expanduser().resolve())
state = tempfile.mkdtemp()
env = {**{k: v for k, v in os.environ.items() if not k.startswith(("CLAUDE_CODE_", "CLAUDECODE", "CLAUDE_AGENT_"))}, "XDG_STATE_HOME": state, "CLAUDARIUM_RUN_DIR": state + "/run", "TERM": "xterm-256color"}

def plain(b): return re.sub(r"\x1b\[[0-9;?<>=]*[A-Za-z]|\x1b\][^\x07\x1b]*(\x07|\x1b\\)|\x1b_[^\x1b]*\x1b\\", "", b.decode(errors="replace"))

w = Window(D, env, "--layout", "overnight", size=(50, 200))
ok = w.until("Processes", 15)
time.sleep(6)
first = plain(w.read(1))
if "trust" in first.lower(): w.send(b"\x00Q"); w.wait(); sys.exit("this folder is not trusted yet; open it in claude once yourself")
pdir = next(Path(state, "claudarium").glob("*-*/"))
settings = json.loads((pdir / "claude-settings.json").read_text())
assert "skillOverrides" not in settings
(pdir / "overrides.json").write_text(json.dumps({"skills": ["find-skills"]}))
w.send(b"\x00C"); time.sleep(10)
settings = json.loads((pdir / "claude-settings.json").read_text())
log = "".join(f.read_text() for f in pdir.glob("events-*.jsonl"))
w.send(b"\x00Q"); code = w.wait()
procs = re.search(r"(\d+) processes", first)
print("processes panel:", procs and procs.group(0), "| claude listed:", " claude " in first)
after = log.split('"Restarted"')[-1]
print("restart event:", '"Restarted"' in log, "| new session started after it:", '"SessionStart"' in after)
print("skill override in settings:", settings.get("skillOverrides"))
print("window exit:", code)
assert procs and int(procs.group(1)) >= 1 and '"Restarted"' in log and '"SessionStart"' in after and settings.get("skillOverrides") == {"find-skills": "off"} and code == 0
print("OK")
