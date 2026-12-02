The refactoring standard: one line per choice, its reason and the issue it
came from. `check-it`'s refactoring reviewer reads it; `ask-it` adds a line
only where the person keeps it.

- A test helper that re-makes one another test module already has is replaced by the existing one, made `pub(super)` (#1).
