# Rebuilds variants.kicad_pcb: a three-channel LED indicator with assembly variants. Its output
# job is in ticad.toml. See ../README.md.
board.new variants.kicad_pcb layers=2 outline=0,0,40,30,r2
netlist.import variants.net
mv J1 6,15
mv R1 18,7
mv R2 18,15
mv R3 18,23
mv D1 30,7
mv D2 30,15
mv D3 30,23
variant.add two-channel
variant.set D3 fitted=no variant=two-channel
variant.set R3 fitted=no variant=two-channel
variant.add bright
variant.set R1 Value=470R MPN=R0603-470R variant=bright
variant.set R2 Value=470R MPN=R0603-470R variant=bright
variant.set R3 Value=470R MPN=R0603-470R variant=bright
zone GND B.Cu 0.5,0.5 39.5,29.5
zone GND F.Cu 0.5,0.5 39.5,29.5
fin 60
refs auto
fill
drc
save
