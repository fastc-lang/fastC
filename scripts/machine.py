"""Executable subset of draft-machines: a single machine with payload-free tags."""
import argparse
from collections import deque
import hashlib
import heapq
import json
from pathlib import Path
import re


class Machine:
    def __init__(self, source):
        # Tokenize everything, including unsupported punctuation: never skip a clause.
        tokens = deque(re.findall(r"[A-Za-z_][A-Za-z_0-9]*|=>|\S", source))

        def take(expected=None):
            if not tokens:
                raise ValueError(f"unexpected end, expected {expected or 'tag'}")
            value = tokens.popleft()
            if expected is not None and value != expected:
                raise ValueError(f"expected {expected}, got {value}")
            return value

        def tag():
            value = take()
            if value == "_" or not re.fullmatch(r"[A-Za-z_][A-Za-z_0-9]*", value):
                raise ValueError(f"invalid tag: {value}")
            return value

        def tags(kind):
            take(kind)
            take("{")
            names = [tag()]
            while tokens and tokens[0] == ",":
                take(",")
                names.append(tag())
            take("}")
            if len(set(names)) != len(names):
                raise ValueError(f"duplicate {kind}")
            return names

        def member(names):
            name = take()
            if name not in names:
                raise ValueError(f"unknown tag: {name}")
            return name

        def axis(names):
            if tokens and tokens[0] == "_":
                take("_")
                return names
            return [member(names)]

        take("machine")
        self.name = tag()
        take("{")
        self.states = tags("states")
        self.events = tags("events")
        take("initial")
        self.initial = member(self.states)
        take(";")
        self.table = {}
        origins = {}
        row = 0
        while tokens and tokens[0] != "}":
            row += 1
            kind = member(["on", "reject"])
            states = axis(self.states)
            take("+")
            events = axis(self.events)
            target = None
            if kind == "on":
                take("=>")
                target = member(self.states)
            take(";")
            for state in states:
                for event in events:
                    key = state, event
                    if key in origins:
                        raise ValueError(f"{state} + {event}: rows {origins[key]} and {row} overlap")
                    origins[key] = row
                    self.table[key] = target
        take("}")
        if tokens:
            raise ValueError(f"unexpected token: {tokens[0]}")
        cells = []
        for state in self.states:
            for event in self.events:
                if (state, event) not in self.table:
                    raise ValueError(f"missing pair; add `reject {state} + {event};` or handle it")
                cells.append([state, event, self.table[state, event]])
        unseen = set(self.states) - self.paths().keys()
        if unseen:
            raise ValueError(f"unreachable: {sorted(unseen)}")
        canonical = json.dumps([self.name, self.initial, cells], separators=(",", ":"))
        self.digest = hashlib.sha256(canonical.encode()).hexdigest()

    def paths(self, start=None, forbidden=()):
        """Shortest predecessor tree, ties broken by event declaration order."""
        start = start or self.initial
        queue = deque([start])
        parents = {start: None}
        while queue:
            state = queue.popleft()
            for event in self.events:
                target = self.table[state, event] or state
                if target not in forbidden and target not in parents:
                    parents[target] = state, event
                    queue.append(target)
        return parents

    @staticmethod
    def path(parents, cursor):
        events = []
        while parents[cursor] is not None:
            cursor, event = parents[cursor]
            events.append(event)
        return events[::-1]

    def replay(self, events):
        state = self.initial
        trace = []
        for event in events:
            if event not in self.events:
                raise ValueError(f"unknown event: {event}")
            target = self.table[state, event]
            if target is not None:
                state = target
            trace.append(dict(event=event, accepted=target is not None, state=state))
        return trace

    def check_absorbing(self, state, steps):
        """Check always(state => next(state)) for all deliveries within steps."""
        if state not in self.states or steps < 0:
            raise ValueError("expected a declared state and nonnegative bound")
        path = self.path(self.paths(), state)
        if len(path) < steps:
            for event in self.events:
                if self.table[state, event] not in (None, state):
                    events = path + [event]
                    return dict(status="counterexample", steps=steps, events=events,
                                trace=self.replay(events))
        return dict(status="no_witness_within_bound", steps=steps)

    def check_at_most_once(self, watched, steps):
        """Shortest trace accepting watched twice; rejections do not count."""
        if watched not in self.events or type(steps) is not int or steps < 0:
            raise ValueError("expected a declared event and nonnegative integer bound")
        # Revisiting a state after the first acceptance changes what can fail.
        start = (self.initial, False)
        parents = {start: None}
        queue = deque([(start, 0)])
        while queue:
            node, depth = queue.popleft()
            if depth == steps:
                break
            state, seen = node
            for event in self.events:
                target = self.table[state, event]
                if target is None:
                    continue
                if seen and event == watched:
                    events = self.path(parents, node) + [event]
                    return dict(status="counterexample", steps=steps, events=events,
                                trace=self.replay(events))
                child = (target, seen or event == watched)
                if child not in parents:
                    parents[child] = node, event
                    queue.append((child, depth + 1))
        return dict(status="no_witness_within_bound", steps=steps)

    def check_response(self, trigger, goals, steps):
        """Find a reachable trigger followed by a goal-free prefix and cycle."""
        if steps < 0 or not goals or not {trigger, *goals} <= set(self.states):
            raise ValueError("expected declared trigger and goals and a nonnegative bound")
        goals = set(goals)
        best = None
        if trigger not in goals:
            prefix = self.path(self.paths(), trigger)
            # After the trigger, every tag on the way to and around the
            # loop must avoid the goals. A finite path alone proves nothing.
            tails = self.paths(trigger, goals)
            for entry in tails:
                stem = prefix + self.path(tails, entry)
                if len(stem) >= steps:
                    continue
                cycle = self.paths(entry, goals)
                for state in cycle:
                    for event in self.events:
                        if (self.table[state, event] or state) != entry:
                            continue
                        events = stem + self.path(cycle, state) + [event]
                        if len(events) <= steps and (best is None or len(events) < len(best[0])):
                            best = events, len(stem)
        if best is None:
            return dict(status="no_witness_within_bound", steps=steps)
        events, loop = best
        return dict(status="counterexample", steps=steps, events=events,
                    loop=loop, trace=self.replay(events))

    def dot(self):
        yield f"// {self.digest}"
        yield f'digraph "{self.name}" {{'
        yield '  0 [shape=point];'
        yield f'  0 -> "{self.initial}";'
        for state in self.states:
            for event in self.events:
                target = self.table[state, event]
                suffix = " (reject)" if target is None else ""
                yield f'  "{state}" -> "{target or state}" [label="{event}{suffix}"];'
        yield "}"

    def fastc(self):
        """Emit one payload-free machine. Prefix tags to avoid fastC keywords."""
        yield f"// {self.name}: {self.digest}"
        for kind, names in [("MachineState", self.states), ("MachineEvent", self.events)]:
            yield f"enum {kind} {{"
            for name in names:
                yield f"    Tag{name},"
            yield "}"
            yield ""
        yield "fn machine_initial() -> MachineState {"
        yield f"    return MachineState_Tag{self.initial};"
        yield "}"
        yield ""
        yield "fn machine_accept(state: mref(MachineState), target: MachineState) -> opt(MachineEvent) {"
        yield "    deref(state) = target;"
        yield "    return none(MachineEvent);"
        yield "}"
        yield ""
        # Three formatted lines per case. Bound both axes independently
        # so a long row and a large number of rows both fit standard P10.
        def dispatch(name, subject, cases):
            width = 16
            for start in range(0, len(cases), width):
                part = name if not start else f"{name}_part_{start}"
                yield f"fn {part}(state: mref(MachineState), input: MachineEvent) -> opt(MachineEvent) {{"
                yield f"    switch ({subject}) {{"
                for tag, action in cases[start:start + width]:
                    yield f"        case {tag}: {{"
                    yield f"            return {action};"
                    yield "        }"
                end = start + width
                fallback = f"{name}_part_{end}(state, input)" if end < len(cases) else "some(input)"
                yield f"        default: {{ return {fallback}; }}"
                yield "    }"
                yield "}"
                yield ""

        rows = []
        for i, state in enumerate(self.states):
            cases = []
            for event in self.events:
                target = self.table[state, event]
                action = ("some(input)" if target is None else
                          f"machine_accept(state, MachineState_Tag{target})")
                cases.append((f"MachineEvent_Tag{event}", action))
            yield from dispatch(f"machine_row_{i}", "input", cases)
            rows.append((f"MachineState_Tag{state}", f"machine_row_{i}(state, input)"))
        yield from dispatch("machine_step", "deref(state)", rows)


def tick(value):
    if type(value) is not int or not 0 <= value < 2**64:
        raise ValueError("expected a u64 tick")
    return value


class VirtualDriver:
    """One destination. A timer's registration number is its generation."""

    def __init__(self, machine, capacity):
        self.machine = machine
        self.capacity = tick(capacity)
        self.now = 0
        self.pending = []
        self.next_id = 0
        self.state = machine.initial
        self.records = []

    def schedule(self, deadline, event):
        if tick(deadline) < self.now:
            raise ValueError("backwards deadline")
        if event not in self.machine.events:
            raise ValueError(f"unknown event: {event}")
        generation = tick(self.next_id)
        self.next_id += 1
        heapq.heappush(self.pending, (deadline, generation, event))
        return generation

    def cancel(self, generation):
        tick(generation)
        for timer in self.pending:
            if timer[1] == generation:
                self.pending.remove(timer)
                heapq.heapify(self.pending)
                return True
        return False

    def deliver(self, event):
        if len(self.records) >= self.capacity:
            raise ValueError("Full: trace capacity reached")
        if event not in self.machine.events:
            raise ValueError(f"unknown event: {event}")
        record = dict(seq=len(self.records), tick=self.now, event=event)
        self.records.append(record)
        target = self.machine.table[self.state, event]
        if target is not None:
            self.state = target
        record.update(accepted=target is not None, state=self.state)

    def advance(self, until):
        if tick(until) < self.now:
            raise ValueError("backwards time")
        while self.pending and self.pending[0][0] <= until:
            deadline, _, event = self.pending[0]
            self.now = deadline
            self.deliver(event)
            heapq.heappop(self.pending)
        self.now = until

    def snapshot(self):
        return dict(schema=1, machine=self.machine.name, digest=self.machine.digest,
                    initial=self.machine.initial, count=len(self.records),
                    records=[row.copy() for row in self.records])

    @classmethod
    def replay(cls, machine, log):
        if not isinstance(log, dict) or not isinstance(log.get("records"), list):
            raise ValueError("invalid trace")
        rows = log["records"]
        driver = cls(machine, len(rows))
        expected = driver.snapshot()
        expected["count"] = len(rows)
        expected["records"] = rows
        if (type(log.get("schema")) is not int or type(log.get("count")) is not int
                or log != expected):
            raise ValueError("trace header, digest or length mismatch")
        for index, row in enumerate(rows):
            try:
                if not isinstance(row, dict) or type(row.get("seq")) is not int:
                    raise ValueError("invalid sequence")
                if row["seq"] != index or type(row.get("accepted")) is not bool:
                    raise ValueError("invalid sequence or outcome")
                driver.advance(row.get("tick"))
                driver.deliver(row.get("event"))
                if driver.records[-1] != row:
                    raise ValueError("divergent outcome")
            except ValueError as exc:
                raise ValueError(f"record {index}: {exc}") from exc
        return driver


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("file", type=Path)
    action = parser.add_mutually_exclusive_group()
    action.add_argument("--dot", action="store_true")
    action.add_argument("--emit-fastc", action="store_true",
                        help="emit fastC enums, initializer and transition function")
    action.add_argument("--replay", nargs="*")
    action.add_argument("--trace", type=Path, help="validate a virtual driver JSON trace")
    action.add_argument("--timers", nargs="+", metavar="TICK:EVENT",
                        help="schedule all inputs at absolute nanoseconds and emit a JSON trace")
    action.add_argument("--absorbing")
    action.add_argument("--at-most-once", metavar="EVENT",
                        help="find two accepted occurrences of an event in one run")
    action.add_argument("--response", nargs="+", metavar="STATE",
                        help="trigger followed by one or more alternative goal states")
    parser.add_argument("--steps", type=int)
    args = parser.parse_args()
    bounded = any(x is not None for x in (args.absorbing, args.response, args.at_most_once))
    if (args.steps is not None) != bounded:
        parser.error("supply --steps exactly with --absorbing, --response or --at-most-once")
    try:
        machine = Machine(args.file.read_text(encoding="utf-8"))
        if args.dot:
            print("\n".join(machine.dot()))
            return
        if args.emit_fastc:
            print("\n".join(machine.fastc()))
            return
        result = dict(machine=machine.name, digest=machine.digest, initial=machine.initial)
        if args.timers:
            driver = VirtualDriver(machine, len(args.timers))
            for timer in args.timers:
                deadline, _, event = timer.partition(":")
                driver.schedule(int(deadline), event)
            driver.advance(2**64 - 1)
            result = driver.snapshot()
        elif args.trace:
            log = json.loads(args.trace.read_text(encoding="utf-8"))
            result = VirtualDriver.replay(machine, log).snapshot()
        elif args.replay is not None:
            result["trace"] = machine.replay(args.replay)
        elif args.absorbing is not None:
            result.update(machine.check_absorbing(args.absorbing, args.steps))
        elif args.at_most_once is not None:
            result.update(machine.check_at_most_once(args.at_most_once, args.steps))
        elif args.response is not None:
            result.update(machine.check_response(args.response[0], args.response[1:], args.steps))
        print(json.dumps(result))
        if result.get("status") == "counterexample":
            raise SystemExit(1)
    except (OSError, ValueError) as error:
        parser.error(str(error))


if __name__ == "__main__":
    main()
