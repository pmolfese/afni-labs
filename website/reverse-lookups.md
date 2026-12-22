# Why three reverse lookups chose different standard vertices

The [ROI lesson](./#lesson-13-roi) compares the teaching left hemisphere
(151,390 vertices) and Colin27 (177,828). Across LD 60, 120 and 141, C
and Rust picked different winners in **3 of 987,654 reverse lookups**.
All three occurred at LD 141. Both programs picked the same ordered
triangle in each case. The winning corner changed.

| Subject | Native target | Rust winner | SUMA winner | First replay step that changed the winner |
| --- | ---: | ---: | ---: | --- |
| A | 99809 | 14096 | 13986 | Project the grid in single precision |
| Colin27 | 115472 | 99685 | 99708 | Round the intersection point to single precision |
| Colin27 | 121016 | 187071 | 187070 | Round the intersection point to single precision |

The nine corner records generated locally contain the fitted center,
native coordinates, flat grid corners and both sets of weights for each
decision. Run the [replay](tools/check_reverse_precision.py) from the guide folder.

```sh
python3 tools/check_reverse_precision.py
```

Casting the final Rust weights to float leaves all three choices unchanged.
Projecting the grid as SUMA does resolves the first case. Rounding the ray
alone leaves the other two unchanged. Rounding the hit before computing
the areas resolves both. The script checks the reconstructed weights
against the saved values.

The LD 120 difference is a separate forward lookup at standard vertex
70699. Rust picks A vertex 79145 and C picks 79146. Neither the forward
nor the reverse discrepancies change the example ROI drawn around A
vertex 77240. The browser checks custom drawings against the composed
lookup differences and reports any affected labels.
