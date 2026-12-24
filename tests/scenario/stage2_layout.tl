board.new board.kicad_pcb 2 "" "" "" ""
draw.rect Edge.Cuts 0,0 80,60
board.setup
stack.set_layer_type B.Cu mixed
netlist.plan board.net lib false false true false true false false false auto
netlist.apply
edit.move -117.000000mm,-19.000000mm true free leave 74696361-6473-3239-0000-000000000003
edit.move -56.000000mm,-19.000000mm true free leave 74696361-6473-3239-0000-000000000004
edit.move -14.000000mm,15.000000mm true free leave 74696361-6473-3239-0000-000000000005
edit.move -89.000000mm,15.000000mm true free leave 74696361-6473-3239-0000-00000000000f
edit.move -56.000000mm,19.000000mm true free leave 74696361-6473-3239-0000-00000000000d
edit.move -81.000000mm,-13.000000mm true free leave 74696361-6473-3239-0000-000000000001
edit.rotate ccw origin 74696361-6473-3239-0000-000000000001
edit.move -69.000000mm,-1.000000mm true free leave 74696361-6473-3239-0000-000000000002
edit.rotate ccw origin 74696361-6473-3239-0000-000000000002
edit.move -78.000000mm,-12.000000mm true free leave 74696361-6473-3239-0000-000000000006
edit.rotate cw origin 74696361-6473-3239-0000-000000000006
edit.move -63.000000mm,-26.000000mm true free leave 74696361-6473-3239-0000-000000000007
edit.rotate ccw origin 74696361-6473-3239-0000-000000000007
edit.rotate ccw origin 74696361-6473-3239-0000-000000000007
edit.move -102.000000mm,6.000000mm true free leave 74696361-6473-3239-0000-00000000000c
edit.rotate ccw origin 74696361-6473-3239-0000-00000000000c
edit.rotate ccw origin 74696361-6473-3239-0000-00000000000c
edit.move -28.000000mm,-11.000000mm true free leave 74696361-6473-3239-0000-000000000008
edit.rotate cw origin 74696361-6473-3239-0000-000000000008
edit.move -42.000000mm,18.000000mm true free leave 74696361-6473-3239-0000-00000000000e
edit.rotate ccw origin 74696361-6473-3239-0000-00000000000e
edit.move -110.000000mm,26.000000mm true free leave 74696361-6473-3239-0000-000000000009
edit.rotate cw origin 74696361-6473-3239-0000-000000000009
edit.move -76.000000mm,-12.000000mm true free leave 74696361-6473-3239-0000-00000000000a
edit.rotate cw origin 74696361-6473-3239-0000-00000000000a
edit.move -59.000000mm,22.000000mm true free leave 74696361-6473-3239-0000-00000000000b
zone.add GND B.Cu "" rect=1,1,79,59
grid.add route 0.1 origin_x=0 origin_y=0 kind=cartesian
grid.set route
route.layer_pair sig F.Cu B.Cu
route.use_pair sig
route.mode walkaround
route.begin P3.1
route.to 17.945 13.855
route.to 29.925 14.475
route.commit
route.begin C1.1
route.to 36.5 20
route.to 36.215 24.815
route.commit
route.begin P2.1
route.to 16 32
route.to 16 44
route.to 19.965 43.775
route.commit
route.begin R3.1
route.to 27.895 43.925
route.commit
route.begin C2.2
route.to 28 34
route.to 22.425 33.395
route.commit
route.begin R1.2
route.to 28 31.8
route.to 34.065 31.355
route.commit
route.begin U1.2
route.to 52 34
route.via
route.to 58.125 33.925
route.commit
route.begin R4.1
route.to 63 34
route.to 63 19
route.to 68.075 19.225
route.commit
route.next_mode
route.begin P4.1
route.to 36.5 42
route.to 36.215 34.325
route.commit
route.begin P4.2
route.to 50 45
route.via
route.to 50 25
route.to 43.125 24.815
route.commit
route.begin U1.4
route.to 39.675 23.675
route.commit
route.begin R1.1
route.to 28 28
route.to 34.065 27.745
route.commit
route.begin U1.7
route.to 38 28
route.via
route.to 41 34.8
route.to 43.125 34.325
route.commit
route.begin R2.1
route.to 45.6 20
route.to 45.275 27.745
route.commit
zone.fill_all
check.drc limit=30 report=all refill=false
fab.export fab true
board.save board.kicad_pcb
