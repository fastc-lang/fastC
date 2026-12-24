### Changed

- **Breaking (unreleased)** — `fastc build`, `fastc fetch` and project-level `fastc check` and `fastc prove` reject Git dependencies without a commit or content hash in `fastc.toml` or a matching `fastc.lock` entry. Run `fastc lock` to record missing pins or use `fastc add` for new dependencies. Path dependencies are unchanged (#326).
