(* Every theorem of the theories below must rest on no oracle (a cheat
   is the oracle "cheat") and no axiom: the HOL4 counterpart of
   formal/theories/Assumptions.v. A theorem read back from a theory file
   carries the tag DISK_THM besides the tags it was saved with; that one
   is expected. Run by check.sh. *)
val theories =
  ["virInts", "virSyntax", "virSemantics", "virTypeSafety", "virExec",
   "virExecSound"];
val _ = List.app (fn t => load (t ^ "Theory")) theories;
fun tainted (_, th) =
  let val (oracles, axioms) = Tag.dest_tag (Thm.tag th)
  in List.exists (fn t => t <> "DISK_THM") oracles orelse not (null axioms)
  end;
val all = List.concat (map DB.thms theories);
val bad = List.filter tainted all;
val _ = List.app (fn (n, _) => print ("tainted: " ^ n ^ "\n")) bad;
val _ =
  if null bad then
    print ("check_tags: " ^ Int.toString (length all) ^
           " theorems, none rests on an oracle or an axiom\n")
  else (print "check_tags: FAILED\n"; OS.Process.exit OS.Process.failure);
