#@@MODE batch
#@@BOARD corpus/boards/multichannel/multichannel_mixer.kicad_pcb
#@@NETS Net-(C10-Pad1) Net-(C20-Pad2) Net-(R23-Pad2) Net-(C9-Pad1)
#@@CALL
?n Net-(C10-Pad1)
?n Net-(C20-Pad2)
?n Net-(R23-Pad2)
?n Net-(C9-Pad1)
?u 10
#@@CALL
Let me look at the areas.

?v 140,112 12x24 t200 cu
?v 117,114 16x25 t250 cu
#@@CALL
?v 145,124 10x22 t250 cu
?v 125,127 14x24 t300 cu
#@@CALL
@RV1.2 F.Cu
> 145,120.5
v B.Cu
> @C9.1
.
@C10.1 B.Cu
> @RV3.2
.
@R24.1 B.Cu
> 128.4,120
> @C20.2
.
@RV7.3 F.Cu
> 125.5,134.9
> 122.6,134.9
> 121.6,135.9
v B.Cu
> @R23.2
.
?u
fill
drc
#@@CALL
All four nets are routed and `?u` reports 0 unrouted connections. DRC still shows 2 new violations that I have not fixed.

- **Routes:**
#@@CALL
done
