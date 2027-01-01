# @r_masseater/h56m-git

This private workspace is the crate `h56m-git`. `Changes` reads what a range of commits or the index adds: the added lines of each file, as Git counts them, and the messages of the commits. It knows nothing about secrets.

- A merge adds only the lines that no parent has.
- A shallow clone gives only the commits whose parents it has, and a partial clone gets the missing files through `git`.
