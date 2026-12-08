import importlib.util, json, os, tempfile, unittest
from pathlib import Path
spec = importlib.util.spec_from_file_location("shift", Path(__file__).parent.parent / "scripts/shift.py")
shift = importlib.util.module_from_spec(spec); spec.loader.exec_module(shift)
OK = ([{"type": "result", "is_error": False}], 0)
def fail(status): return ([{"type": "result", "is_error": True, "api_error_status": status}], 1)
def limit(at): return ([{"type": "rate_limit_event", "rate_limit_info": {"status": "rejected", "resetsAt": at}}, *fail(429)[0]], 1)

class T(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory(); shift.STATE = Path(self.tmp.name); (shift.STATE / "logs").mkdir()
        self.now, self.calls = 1_000_000.0, []
        self.cp(status="in_progress")
    def tearDown(self): self.tmp.cleanup()
    def cp(self, **k): shift.atomic(shift.STATE / "checkpoint.json", k)
    def go(self, script, length=40_000):
        def sleep(s): self.now += s
        def launch(session, resume):
            self.calls.append((self.now, session, resume)); r = script.pop(0)
            if r == "done": self.cp(status="complete"); return OK
            if r == "stop": self.s.stop(); return [], -15
            return r
        self.s = shift.Shift(self.now + length, lambda: self.now, sleep, launch, lambda: 0)
        return self.s.run()
    def test_complete_never_launches(self):
        self.cp(status="complete"); self.assertEqual(self.go([]), "complete"); self.assertEqual(self.calls, [])
    def test_limit_waits_for_reset_then_resumes_same_session(self):
        at = self.now + 9000
        self.assertEqual(self.go([limit(at), "done"]), "complete")
        self.assertGreaterEqual(self.calls[1][0], at + shift.RESET_BUFFER)
        self.assertEqual(self.calls[0][1], self.calls[1][1]); self.assertTrue(self.calls[1][2])
    def test_limit_without_timestamp_backs_off(self):
        self.go([fail(429), fail(429), "done"])
        self.assertGreaterEqual(self.calls[1][0] - self.calls[0][0], 900); self.assertGreaterEqual(self.calls[2][0] - self.calls[1][0], 1800)
    def test_auth_stops(self):
        self.assertEqual(self.go([fail(401)]), "auth"); self.assertEqual(len(self.calls), 1)
    def test_crash_budget(self):
        self.assertIn("crash", self.go([([], 1)] * 9)); self.assertEqual(len(self.calls), shift.MAX_CRASH)
    def test_unknown_budget(self):
        self.go([fail(None)] * 9); self.assertEqual(len(self.calls), shift.MAX_UNKNOWN)
    def test_stop(self): self.assertEqual(self.go(["stop"]), "stopped")
    def test_deadline(self):
        self.assertEqual(self.go([limit(self.now + 99_999)], 5000), "deadline"); self.assertEqual(len(self.calls), 1)
    def test_run_budget(self): self.assertEqual(self.go([OK] * 99), "run budget used")
    def test_active_desktop_session_is_left_alone(self):
        t = shift.STATE / "t.jsonl"; t.write_text(""); os.utime(t, (self.now, self.now)); start = self.now
        self.cp(status="in_progress", desktop_transcript=str(t)); self.go(["done"])
        self.assertGreaterEqual(self.calls[0][0] - start, shift.IDLE_TAKEOVER)
    def test_not_before(self):
        start = self.now; self.cp(status="in_progress", not_before=start + 7000); self.go(["done"])
        self.assertGreaterEqual(self.calls[0][0], start + 7000)
if __name__ == "__main__": unittest.main()
