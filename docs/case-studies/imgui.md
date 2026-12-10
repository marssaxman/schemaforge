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

**Candidate schema.** The host resolves the inclusive ranges against the
supplied view, in request and traversal order. It gives `apply` one
`SelectionEdit` per visited asset, with the asset ID, whether to select
it, and its zero-based position in the expanded batch. The datastore
applies all edits in one proc. Tickets order selected assets and are
internal to the example. The host observes membership and can count the
elements of `selection_order()`. Range expansion is a host convenience.
The datastore owns the ordering guarantee for the whole batch.
[Example source](../../examples/imgui.schemaforge)

| Operation, in order | Observation with order preservation enabled |
| --- | --- |
| Display [90, 12, 45]. Select indices 0 through 1 in forward direction. | Count 2. Enumeration gives [90, 12]. |
| Display [45, 90, 12]. Select index 2 again. | Count and enumeration stay the same. |
| In this view, deselect index 1, then select indices 0 through 1 forward in one batch. | The edits are deselect 90, select 45, select 90. Final count is 3 and enumeration gives [12, 45, 90]. Applying just the deselect on a separate copy gives [12]. |

**Design checks.** The batch retains previously selected assets that never
receive a deselect and preserves their relative order. For the remaining
assets, the first select after their last deselect determines their place
at the end. A later repeat select leaves that place unchanged. Compare
this result with a sequential replay. Test an empty batch, a repeat
select, and a select followed by deselect in the same batch. The nested
scans in the candidate can be quadratic in the number of expanded edits.
