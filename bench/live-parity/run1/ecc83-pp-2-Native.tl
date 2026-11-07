#@@MODE batch
#@@BOARD corpus/boards/ecc83/ecc83-pp.kicad_pcb
#@@NETS Net-(P4-P1) Net-(U1B-K)
#@@CALL
?n Net-(P4-P1)
?n Net-(U1B-K)
?u
?v fit:board t1000
#@@CALL
@P4.1 F.Cu
> @U1.9
.
@R2.1 F.Cu
> 156.21,110.5
> @U1.3
.
fill
drc
?u
#@@CALL
done
