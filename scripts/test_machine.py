from pathlib import Path
import unittest

from machine import Machine, VirtualDriver
from check_machine import conformance

SOURCE = Path(__file__).with_name("fetch.machine").read_text(encoding="utf-8")


class MachineTests(unittest.TestCase):
    def test_large_transition_tables(self):
        # Long prefixes, wide rows and both sides of a dispatch boundary.
        for n, m in [(80, 4), (3, 33), (16, 16), (17, 17)]:
            states = [f"S{i}" for i in range(n)]
            events = [f"E{i}" for i in range(m)]
            lines = ["machine Chain {", "states { " + ", ".join(states) + " }",
                     "events { " + ", ".join(events) + " }", "initial S0;"]
            for i, state in enumerate(states):
                for j, event in enumerate(events):
                    if j % 2:
                        lines.append(f"reject {state} + {event};")
                    else:
                        lines.append(f"on {state} + {event} => S{(i + 1) % n};")
            machine = Machine("\n".join(lines + ["}"]))
            code = "\n".join(conformance(machine))
            self.assertEqual(code.count("fn check_pair_"), n * m)
            self.assertEqual(code.count("if (!check_pair_"), n * m)
            self.assertEqual(code.count("case MachineState_Tag"), n)
            self.assertEqual(code.count("case MachineEvent_Tag"), n * m)
            self.assertEqual(code.count("fn reach_"), n)
            for function in code.split("\nfn ")[1:]:
                self.assertLessEqual(len(function.splitlines()), 60, function)

    def test_at_most_once(self):
        m = Machine(SOURCE)
        for event, steps in [("Close", 1000000), ("Done", 3), ("Start", 0)]:
            self.assertEqual(m.check_at_most_once(event, steps)["status"],
                             "no_witness_within_bound")
        result = m.check_at_most_once("Done", 4)
        self.assertEqual(result["status"], "counterexample")
        self.assertEqual(result["events"], ["Start", "Done", "Start", "Done"])
        self.assertEqual(result["trace"], m.replay(result["events"]))
        for event, steps in [("Missing", 1), ("Done", -1), ("Start", True)]:
            with self.assertRaises(ValueError):
                m.check_at_most_once(event, steps)

    def test_accepted_self_loop_counts(self):
        m = Machine(SOURCE.replace("reject Pending + Start;", "on Pending + Start => Pending;"))
        self.assertEqual(m.check_at_most_once("Start", 2)["events"], ["Start", "Start"])
        self.assertEqual(Machine(SOURCE).check_at_most_once("Start", 2)["status"],
                         "no_witness_within_bound")

    def test_virtual_deadlines(self):
        m = Machine(SOURCE)
        d = VirtualDriver(m, 3)
        stale = d.schedule(10, "Timeout")
        d.schedule(5, "Start")
        d.schedule(10, "Close")
        d.schedule(10, "Timeout")
        self.assertTrue(d.cancel(stale))
        self.assertFalse(d.cancel(stale))
        d.advance(4)
        self.assertEqual(d.records, [])
        d.advance(11)
        self.assertEqual([r["tick"] for r in d.records], [5, 10, 10])
        self.assertEqual([r["event"] for r in d.records], ["Start", "Close", "Timeout"])
        self.assertFalse(d.records[-1]["accepted"])
        log = d.snapshot()
        self.assertEqual(VirtualDriver.replay(m, log).snapshot(), log)

    def test_full_preserves_input(self):
        d = VirtualDriver(Machine(SOURCE), 1)
        d.schedule(1, "Start")
        generation = d.schedule(2, "Done")
        with self.assertRaisesRegex(ValueError, "Full"):
            d.advance(3)
        self.assertEqual(d.state, "Pending")
        self.assertEqual(len(d.records), 1)
        self.assertTrue(d.cancel(generation))

    def test_clock_range(self):
        d = VirtualDriver(Machine(SOURCE), 1)
        d.advance(2**64 - 1)
        for bad in [True, 1.5, -1, 0, 2**64]:
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                d.advance(bad)
            with self.assertRaises(ValueError):
                d.schedule(bad, "Done")

    def test_trace_mismatch(self):
        m = Machine(SOURCE)
        d = VirtualDriver(m, 2)
        d.advance(10)
        d.deliver("Start")
        d.deliver("Done")
        for key, value in [("digest", "changed"), ("schema", True), ("count", 1),
                           ("records", d.records[:-1]), ("initial", "Closed")]:
            with self.subTest(key=key), self.assertRaisesRegex(ValueError, "header"):
                VirtualDriver.replay(m, {**d.snapshot(), key: value})
        for key, value in [("seq", 0), ("tick", 9), ("state", "Pending"),
                           ("accepted", 1), ("event", "Missing")]:
            log = d.snapshot()
            log["records"][1][key] = value
            with self.subTest(key=key), self.assertRaisesRegex(ValueError, "record 1"):
                VirtualDriver.replay(m, log)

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

    def test_pending_prefix_and_stuttering_cycle(self):
        m = Machine(SOURCE)
        goals = ["Idle", "Closed"]
        self.assertEqual(m.check_response("Pending", goals, 1)["status"], "no_witness_within_bound")
        witness = m.check_response("Pending", goals, 2)
        self.assertEqual(witness["events"], ["Start", "Start"])
        self.assertEqual(witness["loop"], 1)
        self.assertFalse(witness["trace"][-1]["accepted"])
        self.assertEqual(m.check_response("Idle", goals, 10)["status"], "no_witness_within_bound")

    def test_cycle_beyond_trigger(self):
        source = """machine Work {
            states { A, B, C, Done } events { Tick, Stop } initial A;
            on A + Tick => B; on B + Tick => C; on C + Tick => B;
            on _ + Stop => Done; reject Done + Tick;
        }"""
        m = Machine(source)
        result = m.check_response("A", ["Done"], 3)
        self.assertEqual(result["events"], ["Tick"] * 3)
        self.assertEqual(result["loop"], 1)
        finished = Machine(source.replace("C + Tick => B", "C + Tick => Done"))
        self.assertEqual(finished.check_response("A", ["Done"], 10)["status"],
                         "no_witness_within_bound")
        with self.assertRaises(ValueError):
            m.check_response("A", ["Missing"], 3)

    def test_closed_reopens(self):
        broken = Machine(SOURCE.replace("reject Closed + _;", "on Closed + _ => Idle;"))
        self.assertEqual(broken.check_absorbing("Closed", 2)["events"], ["Close", "Start"])


if __name__ == "__main__":
    unittest.main()
