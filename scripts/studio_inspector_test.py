"""Negative controls run on the actual UniFFI/SQLite trace."""
from copy import deepcopy
import unittest

from studio_inspector import compare, swift_trace


class InspectorTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.native = swift_trace()

    def test_first_divergence(self):
        candidate = deepcopy(self.native)
        candidate[2]["primary"] = "buy"
        candidate[3]["screen"]["stage"] = "confirmed"
        with self.assertRaisesRegex(ValueError, "frame 3: primary differs"):
            compare(self.native, candidate)

    def test_truncated(self):
        with self.assertRaisesRegex(ValueError, "frame 5: frame count"):
            compare(self.native, self.native[:-1])

    def test_hidden_state(self):
        candidate = deepcopy(self.native)
        candidate[0]["screen"]["snapshot"] = '{"private":"redacted"}'
        with self.assertRaisesRegex(ValueError, "frame 1: snapshot differs$"):
            compare(self.native, candidate)

    def test_both_hosts_changed_order_key(self):
        candidate = deepcopy(self.native)
        candidate[3]["screen"]["effect"]["id"] = "2"
        with self.assertRaisesRegex(ValueError, "frame 4: recovery changed"):
            compare(candidate, candidate)

    def test_both_hosts_repurchase(self):
        candidate = deepcopy(self.native)
        candidate[3]["screen"]["effect"]["operation"] = "purchase"
        with self.assertRaisesRegex(ValueError, "frame 4: both hosts violated"):
            compare(candidate, candidate)


if __name__ == "__main__":
    unittest.main()
