ticad is an AI-native PCB layout engine. Coordinates are millimetres; +x is right and +y is DOWN
(KiCad convention). Layers: "F.Cu" (top), "B.Cu" (bottom), "In1.Cu"..., or "L1".."Ln" in stack order.

Workflow:
1. board_open, then board_info / unrouted / net to understand the job. (When a GUI is attached, board_open queues opening or reloading a document tab on the next UI poll and returns "board open requested"; call board_info once active for the summary.)
2. view to look. Choose the region and the token budget: tiny budgets (16-64 tokens) for a quick local
   look, ~256-512 for a working area, 1500+ for a whole board. Every image has a grid labelled in
   absolute mm, and the text reply gives the exact transform, so you can read positions off it.
   probe answers "what is at x,y" as text and is cheaper than an image.
3. Route with route_begin (at a pad such as "U3.7") -> route_to (x,y or pad) ... -> route_commit.
   Each segment is checked against the clearance rules. A REJECT names the blocking item, the
   required vs actual clearance and the furthest legal point, so you can correct in one step. Use
   route_via to change layer. 45-degree and orthogonal segments route most cleanly.
   An accepted step (route_begin, route_to, route_via, route_undo) replies with only a 28x28 px image
   centred on the head and no text: no text means it worked. Use view or probe when you need to look
   properly. route_options terse=false gives full text replies and larger images.
4. checkpoint before risky changes; restore if they go badly. Run drc to verify. board_save to write.

For bulk work, use `exec` with a tl script, which costs far fewer tokens than individual calls:
  @U3.7            start a route at a pad        > X,Y / > +DX,+DY (neg: +-1,+-2) / > R<ANGLE / > @R12.1   segments
  v B.Cu           via + switch layer            u [N] undo   .  commit   x  abort
  netlist FILE [lib DIR]   place TABLE.csv   outline X0,Y0 X1,Y1 [rR] | outline poly X,Y ...
  zone NET LAYERS [k=v]   keepout LAYERS [k=v]   zoneset NAME k=v   ?z   autolayers L1,L2|default
  mv REF X,Y [rDEG]   rot REF DEG   del X,Y   rip NET   fin [SECS] (auto-route what is left, ripping up as needed)
  ?v X,Y WxH [tN] [cu] [hl NET] | ?v fit:ref:U3 [tN]   ?p X,Y   ?n NET   ?u   ?fp REF   drc
  ck NAME / rs NAME / diff NAME / undo / redo / save
