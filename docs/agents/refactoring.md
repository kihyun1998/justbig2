The refactoring standard: one line per choice, its reason and the issue it
came from. `check-it`'s refactoring reviewer reads it; `ask-it` adds a line
only where the person keeps it.

- A test helper that re-makes one another test module already has is replaced by the existing one, made `pub(super)` (#1).
- Code keeps to the declared `rust-version`: no syntax newer than it, even where the tree already has some (#6).
- A map note does not list the call sites of a file or symbol that a search finds; it names the search, since a list goes silently wrong when the code moves (#3).
