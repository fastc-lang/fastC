# The formal semantics of VIR (#234, RFC 0013).
#
#   make            check every proof
#   make check      ... and fail on any axiom, Admitted or admit
#   make evaluator  build _build/vir_eval, the extracted evaluator
#
# Needs the pinned toolchain (see README.md): Rocq 9.2.1 with its
# standard library, OCaml 4.14.2, ocamlfind and zarith.

ROCQ ?= rocq
OCAMLFIND ?= ocamlfind
THEORIES := Ints Syntax Semantics TypeSafety Exec ExecSound Extract Assumptions

.PHONY: all proofs check evaluator clean

all: proofs

Makefile.rocq: _CoqProject
	$(ROCQ) makefile -f _CoqProject -o Makefile.rocq

proofs: Makefile.rocq
	@mkdir -p extracted
	$(MAKE) -f Makefile.rocq

# Every theorem in Assumptions.v must be closed (no axioms), and no
# proof may end in Admitted or use admit.
check: proofs
	@if grep -nE '\b(Admitted|admit|Axiom|Parameter|Conjecture)\b' theories/*.v \
	    | grep -v '^theories/Assumptions.v:.*(\*'; then \
	  echo "error: an unfinished proof or an axiom (see above)"; exit 1; fi
	@cd theories && $(ROCQ) compile -Q . FastcVir Assumptions.v > ../_assumptions.txt
	@n=$$(grep -c 'Closed under the global context' _assumptions.txt); \
	 want=$$(grep -c '^Print Assumptions' theories/Assumptions.v); \
	 if [ "$$n" != "$$want" ]; then cat _assumptions.txt; \
	   echo "error: $$((want - n)) theorem(s) rest on assumptions"; exit 1; fi; \
	 echo "ok: $$n theorems closed under the global context"

evaluator: proofs
	@mkdir -p _build
	cp extracted/vir_exec.ml extracted/vir_exec.mli driver/main.ml _build/
	cd _build && $(OCAMLFIND) ocamlopt -w -a -package zarith -linkpkg \
	  vir_exec.mli vir_exec.ml main.ml -o vir_eval

clean:
	@if [ -f Makefile.rocq ]; then $(MAKE) -f Makefile.rocq clean; fi
	rm -rf Makefile.rocq Makefile.rocq.conf _build extracted _assumptions.txt \
	  theories/.*.aux theories/*.glob theories/*.vo theories/*.vok theories/*.vos
