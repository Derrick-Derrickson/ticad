#@@MODE all
#@@BOARD corpus/boards/interf_u/interf_u.kicad_pcb
#@@NETS Net-(U5-CS2) /PE+ /D2 /LED2
#@@CALL
?u
#@@CALL
?v 137,88 116x109 t3000
#@@CALL
?v 92,59 10x8 t800
#@@CALL
@R3.1 F.Cu
> @U5.30
.
#@@CALL
?v 177,97 16x16 t1500
#@@CALL
@U9.L13 F.Cu
> 176,95.355
> 176,101
> 177.87,102.87
> @P1.12
#@@CALL
.
#@@CALL
?v 162,107 16x22 t2000
#@@CALL
@U9.N9 F.Cu
> 163.195,115.57
> @U1.16
#@@CALL
.
#@@CALL
?v 176,61 20x42 t2500
#@@CALL
@R5.2 F.Cu
> 176.5,45.115
> 176.5,78.5
> 174.99,80.01
> @U9.F13
#@@CALL
.
fill
drc
#@@CALL
done
