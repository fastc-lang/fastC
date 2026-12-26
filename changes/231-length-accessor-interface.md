### Fixed

- Changing a helper from returning a vector's length to returning a
  constant could leave its callers incorrectly proven. Editing just the
  caller could also lose a valid proof. The verifier now retains the
  accessor body when loading cached modules and tracks its shape in
  function proof keys. Rebuild affected projects with this compiler.
