# @r_masseater/h56m-search

This private workspace is the crate `h56m-search`. `Search` takes the keywords and the regular expressions of all rules and finds where each matches in a text, in one pass over the keywords. The caller says through `Place` which rules apply to a file.

- How a rule is searched (from its keyword, from a literal of its own, in a window or in the whole text) stays inside the crate. Whichever way it picks, the matches are those of the regular expression on the whole text; a random test compares the two.
