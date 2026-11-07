#@@MODE all
#@@BOARD corpus/boards/multichannel/multichannel_mixer.kicad_pcb
#@@NETS Net-(C10-Pad1) Net-(C20-Pad2) Net-(R23-Pad2) Net-(C9-Pad1)
#@@CALL
?u
#@@CALL
?v 134,125 30x24 t2500
#@@CALL
?n Net-(C9-Pad1)
?n Net-(C20-Pad2)
?n Net-(R23-Pad2)
#@@CALL
?p 145,118
?p 145,122.2
#@@CALL
@C9.1 B.Cu
> 146.35,121.2
> 146.35,116.8
> @RV1.2
#@@CALL
.
@C10.1 B.Cu
> @RV3.2
#@@CALL
.
@R24.1 B.Cu
> @C20.2
#@@CALL
.
?v 123,134.5 10x8 t1200
#@@CALL
@R23.2 B.Cu w0.25
> 121.5,134.65
> 124.2,134.65
> @RV7.3
#@@CALL
@R23.2 B.Cu
> 121.5,134.65
> 124.2,134.65
> @RV7.3
#@@CALL
.
fill
drc
#@@CALL
done
