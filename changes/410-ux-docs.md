### Fixed
- `fastc new -t library` exports `add` and widens both inputs before addition so the example passes V3. New manifests show how to add JSON, and `fastc plan` points projects without approved specs to setup instructions.

### Documentation
- Walk through the 1.6 check, test and verification loop, link `guide` and `verify` from the CLI index, and correct release labels. The syntax guide now runs successfully at V3. Standard library help clarifies map capabilities, byte bounds and null argument checks.
- The quickstart covers the 1.6 additions a new user meets first: `fastc new --template`, `verify -- ARGS`, project-wide `fmt` and `fix`, the missing-pin error and `fastc lock`, `fastc stack`, `fastc plan` and the MCP `verify` and `guide` tools. The CLI index lists `stack`, `why`, `report` and `record`.
