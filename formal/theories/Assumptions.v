(** * What the theorems rest on

    [make check] fails unless each theorem below is "Closed under the
    global context": no axiom, no unfinished lemma, no parameter.  The
    RFC's tracking table (docs/rfcs/0013-verified-compiler.md) lists
    every theorem and every gap. *)

From FastcVir Require Import Ints Semantics TypeSafety Exec ExecSound.

Print Assumptions wrap_in_range.
Print Assumptions wrap_id.
Print Assumptions eval_type_safe.
Print Assumptions cond_type_safe.
Print Assumptions xeval_sound.
Print Assumptions sound_all.
Print Assumptions xrun_sound.
