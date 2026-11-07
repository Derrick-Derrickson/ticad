#@@MODE all
#@@BOARD corpus/boards/pic_programmer/pic_programmer.kicad_pcb
#@@NETS Net-(D11-A) Net-(C5-Pad1) Net-(R13-Pad1) Net-(R15-Pad1)
#@@CALL
?u
#@@CALL
?v 135,80 40x70 t3000
#@@CALL
@C5.1 F.Cu
> @R10.2
.
#@@CALL
@D11.2 F.Cu
> @R19.1
.
#@@CALL
?v 135,112 20x14 t1500
#@@CALL
@U2.8 F.Cu
> 131.9,113.4
> 138.8,113.4
> @R13.1
#@@CALL
.
#@@CALL
@RV1.1 F.Cu
> @R15.1
#@@CALL
.
fill
drc
#@@CALL
done
