ticad is an AI-native PCB layout engine. Coordinates are millimetres; +x is right and +y is DOWN
(KiCad convention). Layers: "F.Cu" (top), "B.Cu" (bottom), "In1.Cu"..., or "L1".."Ln" in stack order.

Workflow:
1. board_open, then board_info / unrouted / net to understand the job.
2. view to look. Choose the region and the token budget: tiny budgets (16-64 tokens) for a quick local
   look, ~256-512 for a working area, 1500+ for a whole board. Every image has a grid labelled in
   absolute mm, and the text reply gives the exact transform, so you can read positions off it.
   probe answers "what is at x,y" as text and is cheaper than an image.
3. Route with route_begin (at a pad such as "U3.7") -> route_to (x,y or pad) ... -> route_commit.
   Each segment is checked against the clearance rules. A REJECT names the blocking item, the
   required vs actual clearance and the furthest legal point, so you can correct in one step. Use
   route_via to change layer. 45-degree and orthogonal segments route most cleanly.
4. checkpoint before risky changes; restore if they go badly. Run drc to verify. board_save to write.
