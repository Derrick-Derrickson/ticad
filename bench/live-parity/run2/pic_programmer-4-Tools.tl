#@@MODE all
#@@BOARD corpus/boards/pic_programmer/pic_programmer.kicad_pcb
#@@NETS Net-(D11-A) Net-(C5-Pad1) Net-(R13-Pad1) Net-(R15-Pad1)
#@@CALL
?u
#@@CALL
?v 135,80 40x70 t3000
#@@CALL
@R10.2 F.Cu
> @C5.1
#@@CALL
.
@R19.1 F.Cu
> 146.685,83.82
#@@CALL
> @D11.2
.
#@@CALL
?v 135,112 16x12 t1200
#@@CALL
@R13.1 F.Cu
> 138.5,113.6
> 132.6,113.6
> @U2.8
#@@CALL
.
#@@CALL
@R15.1 F.Cu
> @RV1.1
#@@CALL
.
fill
drc
#@@CALL
done
