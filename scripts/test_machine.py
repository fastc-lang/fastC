from pathlib import Path
import unittest

from machine import Machine

SOURCE = Path(__file__).with_name("fetch.machine").read_text(encoding="utf-8")


class MachineTests(unittest.TestCase):
    def test_invalid(self):
        for old, new, message in [
            ("reject Closed + _;", "", "missing pair"),
            ("reject Closed + _;", "reject Closed + _; reject Closed + Done;", "overlap"),
            ("=> Pending;", "=> Idle;", "unreachable"),
            ("=> Pending;", "=> Missing;", "unknown tag"),
            ("Idle, Pending", "Idle, Idle", "duplicate"),
            ("initial Idle;", "initial _;", "unknown tag"),
            ("Start,", "Start(u64),", "expected"),
            ("}", "} garbage", "expected|unexpected"),
        ]:
            with self.subTest(old=old), self.assertRaisesRegex(ValueError, message):
                Machine(SOURCE.replace(old, new))

    def test_rejections(self):
        m = Machine(SOURCE)
        trace = m.replay(["Start", "Close", "Timeout"])
        self.assertEqual(trace[-1], dict(event="Timeout", accepted=False, state="Closed"))
        self.assertEqual(m.check_absorbing("Closed", 32)["status"], "no_witness_within_bound")
        with self.assertRaises(ValueError):
            m.replay(["Bogus"])

    def test_shortest_witness(self):
        m = Machine(SOURCE)
        self.assertEqual(m.check_absorbing("Pending", 1)["status"], "no_witness_within_bound")
        result = m.check_absorbing("Pending", 2)
        self.assertEqual(result["events"], ["Start", "Done"])
        self.assertEqual(m.replay(result["events"]), result["trace"])
        self.assertEqual(m.check_absorbing("Idle", 1)["events"], ["Start"])
        with self.assertRaises(ValueError):
            m.check_absorbing("Closed", -1)

    def test_digest_and_graph(self):
        m = Machine(SOURCE)
        expanded = " ".join(f"reject Closed + {event};" for event in m.events)
        self.assertEqual(m.digest, Machine(SOURCE.replace("reject Closed + _;", expanded)).digest)
        self.assertNotEqual(m.digest, Machine(SOURCE.replace("reject Closed + _;",
                                                            "on Closed + _ => Closed;")).digest)
        graph = "\n".join(m.dot())
        self.assertIn(m.digest, graph)
        self.assertEqual(graph.count(" -> "), 13)
        self.assertIn('"Closed" -> "Closed" [label="Timeout (reject)"]', graph)


if __name__ == "__main__":
    unittest.main()
