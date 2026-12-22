The refactoring standard: one line per choice, its reason and the issue it
came from. `check-it`'s refactoring reviewer reads it; `ask-it` adds a line
only where the person keeps it.

- A test helper that re-makes one another test module already has is replaced by the existing one, made `pub(super)` (#1).
- Code keeps to the declared `rust-version`: no syntax newer than it, even where the tree already has some (#6).
- A map note does not list the call sites of a file or symbol that a search finds; it names the search, since a list goes silently wrong when the code moves (#3).
- The generic and generic refinement decoders keep their own run windows: sharing one ties two decoders' layouts and speed together (#17).
- The function that allocates charges the allocation budget for it: a caller that works out the size again goes silently wrong when the allocated type changes (#23).
- `huffman_symbols` in `src/symbol_dict.rs` keeps its own byte position rather than one `HuffmanState`: the reader counts bits in `usize`, which can overflow past 512 MiB of data on a 32-bit target (#23).
- The arms of `dispatch_segment` that refuse a region stay one per type: each names its region in the error message, which a joined arm would lose (#22).
- A test constant another test module already has is imported from it, made `pub(super)`, as a helper is (#28).
