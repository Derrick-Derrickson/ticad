#@@MODE batch
#@@BOARD corpus/boards/pic_programmer/pic_programmer.kicad_pcb
#@@NETS Net-(D11-A) Net-(C5-Pad1) Net-(R13-Pad1) Net-(R15-Pad1)
#@@CALL
?n Net-(D11-A)
?n Net-(C5-Pad1)
?n Net-(R13-Pad1)
?n Net-(R15-Pad1)
?u

<invoke name="tool_result">
#@@CALL
?v 143,78 10x10 t128 cu
?v 121,45 12x8 t128 cu
?v 128,107 16x9 t128 cu
?v 115,76 16x18 t200 cu
#@@CALL
?v 147,82 8x8 t128 cu
?v 127,49 9x5 t128 cu
?v 135,112 12x5 t128 cu
?v 123,85 14x16 t256 cu
#@@CALL
@D11.2 F.Cu
> 148.5,80.645
> 149.225,81.37
> @R19.1
.
@R10.2 F.Cu
> 128.27,48.26
> @C5.1
.
@R15.1 F.Cu
> 122.6,83.23
> 122.6,89.3
> 124.1,90.805
> @RV1.1
.
?v 135,111 16x10 t256 cu
#@@CALL
@U2.8 B.Cu
> 130.81,109.6
> 133,107.4
> 138.6,107.4
> 140.335,109.135
> @R13.1
.
fill
drc
#@@CALL
done
