### Fixed
- Check refined fields after preceding calls and store indices. Reordering a field past a mutation can invalidate its proof (#329, #641, #645).
- Check postconditions on implicit void returns after deferred statements (#645).
