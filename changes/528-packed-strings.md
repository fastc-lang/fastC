String concatenation uses one packed allocation for nonempty output.
Cloning and concatenating empty vectors or strings avoid allocation.
The prelude proof suite checks both string length contracts.
