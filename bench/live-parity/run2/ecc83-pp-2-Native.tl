#@@MODE batch
#@@BOARD corpus/boards/ecc83/ecc83-pp.kicad_pcb
#@@NETS Net-(P4-P1) Net-(U1B-K)
#@@CALL
?n Net-(P4-P1)
?n Net-(U1B-K)
?v fit:board t1000
#@@CALL
@U1.9 F.Cu
> @P4.1
.
@U1.3 F.Cu
> 155.5,104
> @R2.1
.
fill
drc
#@@CALL
done
