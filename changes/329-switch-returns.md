### Fixed
- A switch whose cases and explicit default all directly return no longer reports a reachable end-of-function trap. The generated C still has its defensive trap (#329).
