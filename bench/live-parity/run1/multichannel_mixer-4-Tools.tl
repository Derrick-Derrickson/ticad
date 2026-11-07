#@@MODE all
#@@BOARD corpus/boards/multichannel/multichannel_mixer.kicad_pcb
#@@NETS Net-(C10-Pad1) Net-(C20-Pad2) Net-(R23-Pad2) Net-(C9-Pad1)
#@@CALL
?u
#@@CALL
?v 134,125 30x25 t2000
#@@CALL
@RV1.2 F.Cu
> 145,120.3
v B.Cu
> @C9.1
.
#@@CALL
@C10.1 B.Cu
> @RV3.2
.
#@@CALL
@R24.1 B.Cu
> @C20.2
.
#@@CALL
?v 123,135.5 10x8 t1200
#@@CALL
@R23.2 B.Cu
> 122,135.9
> 123.9,134.5
> @RV7.3
.
#@@CALL
fill
drc
#@@CALL
done
