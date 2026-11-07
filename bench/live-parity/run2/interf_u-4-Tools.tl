#@@MODE all
#@@BOARD corpus/boards/interf_u/interf_u.kicad_pcb
#@@NETS Net-(U5-CS2) /PE+ /D2 /LED2
#@@CALL
?u
#@@CALL
?v 92,59 10x8 t800
#@@CALL
@R3.1 F.Cu
> @U5.30
.
#@@CALL
?v 170,104 30x30 t2500
#@@CALL
@U9.N9 F.Cu
> 163.195,115.3
> @U1.16
.
#@@CALL
@U9.L13 F.Cu
> 175.5,92.71
> 180.5,101.27
> @P1.12
.
#@@CALL
?v 176,61 30x44 t3000
#@@CALL
@R5.2 F.Cu
> 177,43.6
> 177,78.8
> 174.6,78.8
> @U9.F13
.
#@@CALL
fill
drc
#@@CALL
done
