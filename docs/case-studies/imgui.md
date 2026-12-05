# Dear ImGui · multi-selection across a reordered view

A shift-click refers to a range in the displayed list. The asset browser
maps each display index to the asset's persistent ID. In v1.91.8,
`ImGuiSelectionBasicStorage` keeps ID/value pairs, a count, and a sequence
counter. Zero means unselected. A transition to selected gets an order
value. Enumeration can optionally preserve selection order. The caller
can test membership without knowing how many deselected entries remain in
storage. [Asset browser adapter](https://github.com/ocornut/imgui/blob/v1.91.8/imgui_demo.cpp#L10249-L10266)
· [Membership and enumeration](https://github.com/ocornut/imgui/blob/v1.91.8/imgui_widgets.cpp#L8057-L8139)
· [Request application](https://github.com/ocornut/imgui/blob/v1.91.8/imgui_widgets.cpp#L8159-L8229)

**Schema sketch.** For one selection, use `Selected(asset_id unique,
selection_order)`. A batch receives an ordered view of unique asset IDs
and a sequence of select/deselect requests over inclusive index ranges.
Resolve the indices in the view supplied for that batch. Count selected
rows. The implementation can retain zero-valued entries or remove them.

| Operation, in order | Observation with order preservation enabled |
| --- | --- |
| Display [90, 12, 45]. Select indices 0 through 1 in forward direction. | Count 2. Enumeration gives [90, 12]. |
| Display [45, 90, 12]. Select index 2 again. | Count and enumeration stay the same. |
| In this view, deselect index 1, then select indices 0 through 1 forward. | After deselection only 12 remains. Final enumeration gives [12, 45, 90]. |

**Design test.** The last two requests overlap. Unioning their index
ranges before evaluation changes the result. A scan can implement them
as successive edits to a membership relation. The upstream batch path
can append and sort entries for large ranges. Compare membership, count,
and requested enumeration order across implementations. Display sorting
and selection order each need their own input to the contract.
