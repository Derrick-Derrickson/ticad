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
?v 86,52 14x14 t200 cu
?v fit:ref:U9 t600 cu
?v 155,90 35x35 t800 cu
?v 165,38 25x48 t800 cu
#@@CALL
@U5.30 F.Cu
> @R3.1
.
?v 178,95 34x40 t800 cu
?v 170,60 30x45 t800 cu
?v 162,108 14x18 t400 cu
#@@CALL
@U9.L13 F.Cu
> 176,92.71
> 176,96.77
> @P1.12
.
@U9.N9 F.Cu
> 163.195,113.5
> 161.925,114.77
> @U1.16
.
@U9.F13 F.Cu
> 175,80.01
> 175,74
> 176,73
> 176,42.037
> @R5.2
.
#@@CALL
fill
drc
#@@CALL
save
done
