# Rebuilds blinker.kicad_pcb: a two-layer 555 LED blinker. See ../README.md.
board.new blinker.kicad_pcb layers=2 outline=0,0,40,30,r2
netlist.import blinker.net
mv J1 5,15
mv U1 20,15
mv R1 29,9
mv R2 29,14
mv C1 29,19
mv C2 29,24
mv R3 11,21
mv D1 11,25
zone GND F.Cu 0.5,0.5 39.5,29.5
zone GND B.Cu 0.5,0.5 39.5,29.5
fin 60
refs auto
fill
drc
save
