#@@MODE batch
#@@BOARD corpus/boards/pic_programmer/pic_programmer.kicad_pcb
#@@NETS Net-(D11-A) Net-(C5-Pad1) Net-(R13-Pad1) Net-(R15-Pad1)
#@@CALL
?n Net-(D11-A)
?n Net-(C5-Pad1)
?n Net-(R13-Pad1)
?n Net-(R15-Pad1)
?u
#@@CALL
?v 143,77 10x10 t128 cu
?v 122,45 10x8 t128 cu
?v 128,108 15x8 t192 cu
?v 115,76 16x18 t256 cu
#@@CALL
@D11.2 F.Cu
> 146.685,81.28
> 149.225,83.82
> @R19.1
.
@R10.2 F.Cu
> 125.73,49.53
> @C5.1
.
@U2.8 B.Cu
> @R13.1
#@@CALL
x
?v 135,111 16x10 t256
?v 123,85 16x16 t256
#@@CALL
@U2.8 F.Cu
> 130.81,114.0
> 139.2,114.0
> 140.335,112.865
> @R13.1
.
@R15.1 F.Cu
> 122.5,83.13
> 125.5,86.13
> 125.5,88.67
> @RV1.1
.
#@@CALL
fill
drc
#@@CALL
done
