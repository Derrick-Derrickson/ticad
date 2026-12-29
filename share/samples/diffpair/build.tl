# Rebuilds diffpair.kicad_pcb: four layers with ground and power planes and two differential
# pairs. See ../README.md.
board.new diffpair.kicad_pcb layers=4 planes=In1.Cu,In2.Cu outline=0,0,42,30,r2
netlist.import diffpair.net
netclass LVDS width=0.2 clearance=0.2 diffwidth=0.2 diffgap=0.2
netclass.assign /IN_* LVDS
netclass.assign /OUT_* LVDS
diffpair.define LINE_IN /IN_P /IN_N
diffpair.define LINE_OUT /OUT_P /OUT_N
mv J1 6,15
mv U1 26,15
mv J2 36,15
mv R1 19,15 r270
mv C1 31,11
mv C2 31,19
zone GND In1.Cu 0.5,0.5 41.5,29.5
zone +3V3 In2.Cu 0.5,0.5 41.5,29.5
via.place 30.4,13.095 net=+3V3
via.place 30.4,16.905 net=GND
via.place 30.2,9.6 net=+3V3
via.place 31.8,9.6 net=GND
via.place 30.2,20.4 net=+3V3
via.place 31.8,20.4 net=GND
@U1.8
> 30.4,13.095
c
@U1.5
> 30.4,16.905
c
@C1.1
> 30.2,9.6
c
@C1.2
> 31.8,9.6
c
@C2.1
> 30.2,20.4
c
@C2.2
> 31.8,20.4
c
# Input pair, mirrored about y = 15, through the termination resistor.
@J1.2
> 10,13.73
> 11.07,14.8
> 17.8,14.8
> 18.4,14.2
> 19,14.2
c
@J1.3
> 10,16.27
> 11.07,15.2
> 17.8,15.2
> 18.4,15.8
> 19,15.8
c
@R1.1
> 22.7,14.2
> 22.865,14.365
> 23.3,14.365
c
@R1.2
> 22.7,15.8
> 22.865,15.635
> 23.3,15.635
c
# Output pair.
@U1.7
> 32,14.365
> 32.635,13.73
> 36,13.73
c
@U1.6
> 32,15.635
> 32.635,16.27
> 36,16.27
c
refs auto
fill
drc
save
