### Added
- Project builds write a hash-chained `provenance.json` with per-function work order attribution, current and approved spec versions and the proof manifest hash when bundled. `fastc why` queries it and both SBOM formats include its chain head (#264).
