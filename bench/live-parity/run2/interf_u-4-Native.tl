#@@MODE batch
#@@BOARD corpus/boards/interf_u/interf_u.kicad_pcb
#@@NETS Net-(U5-CS2) /PE+ /D2 /LED2
#@@CALL
?n Net-(U5-CS2)
?n /PE+
?n /D2
?n /LED2
?u 10
#@@CALL
?v 86,54 12x10 t128
?v fit:net:/PE+ t256
?v fit:net:/D2 t256
?v fit:net:/LED2 t400
?fp U9
#@@CALL
@U9.N9 F.Cu
> 163.195,115.6
> @U1.16
.
@U9.L13 F.Cu
> 175.5,94.855
> 175.5,102.87
> @P1.12
.
@R5.2 F.Cu
> 177,44.615
> 177,80.01
> @U9.F13
.
?v 92,59 8x7 t200
?v 92,59 8x7 t200 on B.Cu
#@@CALL
Straight vertical path between pads looks clear on B.Cu.

@U5.30 B.Cu
> @R3.1
.
fill
drc
#@@CALL
done
