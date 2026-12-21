(** * Extraction of the executable evaluator

    [xrun] (Exec.v) is extracted to OCaml and linked with the driver in
    [formal/driver/], which reads VIR programs written by
    [fastc::vir::sexp] and prints one outcome per run.  The differential
    test [formal_evaluator_agrees_with_vir_eval] compares those outcomes
    with [fastc::vir::eval].

    Extraction itself is not verified (see the RFC's trusted base).  The
    only realised types are [nat] as OCaml [int] (parameter positions,
    the call depth and the structural gas; all far below [max_int]) and
    [string] / [ascii] as OCaml [char list] / [char].  Integers ([Z]) are
    extracted as their binary inductive definition, so no machine
    arithmetic stands in for the semantics. *)

From Stdlib Require Extraction.
From Stdlib Require Import ExtrOcamlBasic ExtrOcamlNatInt ExtrOcamlString.
From FastcVir Require Import Ints Syntax Semantics Exec.

Set Extraction Output Directory "extracted".
Extraction "vir_exec.ml" xrun.
