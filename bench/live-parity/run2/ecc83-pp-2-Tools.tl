#@@MODE all
#@@BOARD corpus/boards/ecc83/ecc83-pp.kicad_pcb
#@@NETS Net-(P4-P1) Net-(U1B-K)
#@@CALL
?n Net-(P4-P1)
?n Net-(U1B-K)
#@@CALL
?v 150,113 30x42 t1500
#@@CALL
@U1.9 F.Cu
> @P4.1
#@@CALL
.
@U1.3 F.Cu
> 156.21,110.5
> @R2.1
#@@CALL
.
fill
drc
#@@CALL
done
