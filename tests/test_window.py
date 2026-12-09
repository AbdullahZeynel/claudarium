"""End to end: a daemon running a stand-in program, with real windows in pseudo-terminals."""
import fcntl, os, pty, re, select, struct, subprocess, tempfile, termios, time, unittest
from pathlib import Path
BIN = os.environ.get("CLAUDARIUM_BIN", str(Path(__file__).parent.parent / "target/release/claudarium"))
CHILD = r"""printf 'READY\033[?2004h\n'; while IFS= read -r l; do case "$l" in *size*) stty size;; *copy*) printf '\033]52;c;aGVsbG8=\007COPIED\n';; *ask*) printf '\033]52;c;?\007ASKED\n';; *many*) echo FIRST-MARKER; seq 1 300 | sed 's/.*/-/'; echo LAST-MARKER;; *) printf 'GOT[%s]\n' "$l" | cat -v;; esac; done"""

class Window:
    def __init__(self, d, env, *args, size=(40, 140)):
        self.pid, self.fd = pty.fork()
        if self.pid == 0:
            time.sleep(0.2); os.execve(BIN, [BIN, *args, d], env)
        fcntl.ioctl(self.fd, termios.TIOCSWINSZ, struct.pack("HHHH", *size, 0, 0)); self.out = b""
    def read(self, secs):
        end = time.time() + secs
        while time.time() < end:
            if select.select([self.fd], [], [], 0.1)[0]:
                try: self.out += os.read(self.fd, 65536)
                except OSError: break
        return self.out
    def until(self, text, secs=6):
        """Text as drawn. Spaces are ignored, because unchanged blanks are skipped with cursor moves."""
        end = time.time() + secs
        while time.time() < end:
            if text.replace(" ", "") in re.sub(rb"\x1b\[[0-9;?<>=]*[A-Za-z]|\x1b\][^\x07\x1b]*(\x07|\x1b\\)|\x1b_[^\x1b]*\x1b\\", b"", self.read(0.2)).decode(errors="replace").replace(" ", ""): return True
        return False
    def send(self, b): self.out = b""; os.write(self.fd, b)
    def wait(self): self.read(1.5); return os.waitpid(self.pid, 0)[1]

class T(unittest.TestCase):
    def setUp(self):
        self.t = tempfile.TemporaryDirectory(); t = self.t.name; self.d = t + "/p"; os.mkdir(self.d); os.mkdir(t + "/run", 0o700)
        self.env = {"PATH": os.environ["PATH"], "HOME": t, "TERM": "xterm-256color", "XDG_RUNTIME_DIR": t + "/run", "XDG_STATE_HOME": t + "/state"}
        self.srv = subprocess.Popen([BIN, "serve-program", self.d, "--", "sh", "-c", CHILD], env=self.env); time.sleep(0.5)
    def tearDown(self): self.srv.kill(); self.srv.wait(); self.t.cleanup()
    def test_two_windows_share_one_session(self):
        a = Window(self.d, self.env); self.assertTrue(a.until("READY")); self.assertIn("DEMO DATA", a.out.decode(errors="replace"))
        a.send("merhaba ğüş\r".encode()); self.assertTrue(a.until("GOT[merhaba"))
        b = Window(self.d, self.env, "--panel", "claude"); self.assertTrue(b.until("GOT[merhaba"), "late window gets the current screen")
        a.send(b"from a\r"); self.assertTrue(b.until("GOT[from"), "and later output")
        b.send(b"size\r"); self.assertTrue(b.until("34 138"), "Claude's size follows the window that shows it")
        a.send(b"\x00q"); self.assertEqual(a.wait(), 0); self.assertIn(b"\x1b[?1049l", a.out); self.assertIsNone(self.srv.poll(), "closing a window keeps the session")
        b.send(b"\x00Q"); self.assertEqual(b.wait(), 0); self.assertEqual(self.srv.wait(5), 0, "Q ends it"); self.assertEqual(os.listdir(self.t.name + "/run/claudarium"), [])
    def test_paste_and_clipboard(self):
        a = Window(self.d, self.env); self.assertTrue(a.until("READY"))
        a.send(b"\x1b[200~pasted\x1b[201~\r"); self.assertTrue(a.until("[200~pasted"), "bracketed paste passes through")
        a.send(b"copy\r"); self.assertTrue(a.until("COPIED")); self.assertIn(b"\x1b]52;c;aGVsbG8=", a.out)
        a.send(b"ask\r"); self.assertTrue(a.until("ASKED")); self.assertNotIn(b"]52;c;?", a.out, "clipboard reads are not forwarded")
        self.srv.kill(); self.srv.wait(); self.assertTrue(a.until("Claude has exited")); a.send(b"\x00q"); self.assertEqual(a.wait(), 0)
    def test_queue_waits_for_turn_end(self):
        import json, socket
        a = Window(self.d, self.env); self.assertTrue(a.until("READY"))
        sock = self.t.name + "/run/claudarium/" + os.listdir(self.t.name + "/run/claudarium")[0]
        c = socket.socket(socket.AF_UNIX); c.connect(sock); c.sendall(json.dumps({"Queue": "queued-hello"}).encode() + b"\n")
        self.assertFalse(a.until("GOT[", 2.5), "nothing is sent before Claude has finished a turn")
        hook = lambda ev: subprocess.run([BIN, "hook"], input=json.dumps({"hook_event_name": ev}).encode(), env={**self.env, "CLAUDARIUM_SOCK": sock}, check=True)
        hook("UserPromptSubmit"); hook("Stop")
        self.assertTrue(a.until("queued-hello", 6), "sent once the turn ended")
        hook("Stop"); time.sleep(2.5)
        log = "".join(f.read_text() for f in Path(self.t.name, "state").rglob("events-*.jsonl"))
        self.assertEqual(log.count('"QueueSent"'), 1, "and only once")
        c.close(); a.send(b"\x00q"); self.assertEqual(a.wait(), 0)
    def test_scrollback_in_inline_mode(self):
        a = Window(self.d, self.env); self.assertTrue(a.until("READY"))
        a.send(b"many\r"); self.assertTrue(a.until("LAST-MARKER"))
        for _ in range(12): a.send(b"\x1b[<64;60;20M" * 10); time.sleep(0.05)  # a real wheel sends one report at a time
        self.assertTrue(a.until("FIRST-MARKER", 3), "wheel up shows earlier lines")
        a.send(b"x"); self.assertTrue(a.until("LAST-MARKER", 3), "typing returns to the bottom")
        a.send(b"\x00q"); self.assertEqual(a.wait(), 0)
    def test_layouts_editor_and_notifications(self):
        import json
        t = self.t.name; bin_ = t + "/bin"; os.mkdir(bin_)
        Path(bin_, "kitty").write_text("#!/bin/sh\necho \"$@\" >> %s/kitty.log\n" % t); os.chmod(bin_ + "/kitty", 0o755)
        Path(self.d, "notes.md").write_text("hi")
        env = {**self.env, "PATH": bin_ + ":" + self.env["PATH"], "EDITOR": "myeditor", "KITTY_WINDOW_ID": "1"}
        a = Window(self.d, env); self.assertTrue(a.until("READY"))
        a.send(b"\x00Smine\r"); time.sleep(1)
        self.assertIn("mine", json.loads(Path(t, "state/claudarium/layouts.json").read_text()), "named layout saved")
        a.send(b"\x00enotes\r"); time.sleep(1.5)
        a.send(b"\x00d")
        for _ in range(50):
            log = Path(t, "kitty.log").read_text()
            if "--panel" in log: break
            time.sleep(0.1)
        self.assertRegex(log, r"exec myeditor.*notes.md", "the editor opens in a new kitty window")
        self.assertIn("--panel", log, "a detached panel opens in a new kitty window")
        sock = t + "/run/claudarium/" + os.listdir(t + "/run/claudarium")[0]
        a.send(b"\x1b[O"); time.sleep(0.5)  # the window loses focus
        subprocess.run([BIN, "hook"], input=json.dumps({"hook_event_name": "PermissionRequest", "tool_name": "Bash"}).encode(), env={**self.env, "CLAUDARIUM_SOCK": sock}, check=True)
        self.assertTrue(a.until("needs you", 4) or b"]99;" in a.read(1))
        self.assertIn(b"\x1b]99;i=claudarium;Claude needs you", a.out, "kitty desktop notification when unfocused")
        a.send(b"\x00q"); self.assertEqual(a.wait(), 0)
if __name__ == "__main__": unittest.main()
