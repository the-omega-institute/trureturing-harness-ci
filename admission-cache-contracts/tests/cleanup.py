"""Check the two exact Python fixtures without starting or signalling any process."""
import io
from pathlib import Path
import runpy
import signal
import unittest
from unittest.mock import Mock, call, patch

TESTS = Path(__file__).resolve().parent
ORIGINAL = TESTS.parent / "source/lib/lean_build_lock_contract.py"
CORRECTION = TESTS / "fixtures/build_lock_295.py"


def cleanup(path):
    return runpy.run_path(str(path))["LeanBuildLockTests"].cleanup_process


class CleanupTests(unittest.TestCase):
    def exercise(self, path, signals, *, live=False, refused=None):
        child = Mock(pid=73, stdin=io.StringIO(), stdout=io.StringIO())
        child.poll.return_value = None if live else 2
        with patch("os.killpg", side_effect=signals) as kill:
            if refused is not None:
                with self.assertRaises(PermissionError) as error:
                    cleanup(path)(child)
                self.assertIs(error.exception, signals[refused])
                child.wait.assert_not_called()
            else:
                cleanup(path)(child)
                child.wait.assert_called_once_with()
        calls = [call(73, signal.SIGKILL)]
        if len(signals) == 2:
            calls.append(call(73, 0))
        self.assertEqual(kill.call_args_list, calls)
        self.assertEqual(child.stdin.closed, refused is None)
        self.assertEqual(child.stdout.closed, refused is None)

    def test_successful_kill_or_absent_group_reaps_and_closes_pipes(self):
        for path in (ORIGINAL, CORRECTION):
            with self.subTest(path=path):
                self.exercise(path, [None], live=True)
                self.exercise(path, [ProcessLookupError()])

    def test_only_295_recovers_after_denial_for_an_exited_leader_and_absent_group(self):
        self.exercise(ORIGINAL, [PermissionError()], refused=0)
        self.exercise(CORRECTION, [PermissionError(), ProcessLookupError()])

    def test_denial_for_a_live_leader_is_always_visible(self):
        for path in (ORIGINAL, CORRECTION):
            with self.subTest(path=path):
                self.exercise(path, [PermissionError()], live=True, refused=0)

    def test_295_preserves_denial_for_surviving_descendants_or_refused_probe(self):
        self.exercise(CORRECTION, [PermissionError(), None], refused=0)
        self.exercise(CORRECTION, [PermissionError(), PermissionError()], refused=1)


if __name__ == "__main__":
    unittest.main()
