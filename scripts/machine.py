"""Executable subset of draft-machines: a single machine with payload-free tags."""
import argparse
from collections import deque
import hashlib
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

    def paths(self):
        """Shortest predecessor tree, ties broken by event declaration order."""
        queue = deque([self.initial])
        parents = {self.initial: None}
        while queue:
            state = queue.popleft()
            for event in self.events:
                target = self.table[state, event]
                if target is not None and target not in parents:
                    parents[target] = state, event
                    queue.append(target)
        return parents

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
        parents = self.paths()
        path = []
        cursor = state
        while cursor != self.initial:
            cursor, event = parents[cursor]
            path.append(event)
        if len(path) < steps:
            for event in self.events:
                if self.table[state, event] not in (None, state):
                    events = path[::-1] + [event]
                    return dict(status="counterexample", steps=steps, events=events,
                                trace=self.replay(events))
        return dict(status="no_witness_within_bound", steps=steps)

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


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("file", type=Path)
    action = parser.add_mutually_exclusive_group()
    action.add_argument("--dot", action="store_true")
    action.add_argument("--replay", nargs="*")
    action.add_argument("--absorbing")
    parser.add_argument("--steps", type=int)
    args = parser.parse_args()
    if (args.steps is None) != (args.absorbing is None):
        parser.error("--steps and --absorbing must be used together")
    try:
        machine = Machine(args.file.read_text(encoding="utf-8"))
        if args.dot:
            print("\n".join(machine.dot()))
            return
        result = dict(machine=machine.name, digest=machine.digest, initial=machine.initial)
        if args.replay is not None:
            result["trace"] = machine.replay(args.replay)
        elif args.absorbing is not None:
            result.update(machine.check_absorbing(args.absorbing, args.steps))
        print(json.dumps(result))
        if result.get("status") == "counterexample":
            raise SystemExit(1)
    except (OSError, ValueError) as error:
        parser.error(str(error))


if __name__ == "__main__":
    main()
