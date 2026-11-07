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
?v 140,112 12x26 t256 cu
?v 117,114 16x26 t256 cu
?fp RV1
?fp C9
?fp RV7
?fp R23
#@@CALL
?v 145,119 10x10 t200 cu
?v 145,132 8x6 t150 cu
?v 128.4,119 8x7 t150 cu
?v 123,134.5 9x5 t150 cu
#@@CALL
@RV1.2 F.Cu
> 145,120.6
v B.Cu
> @C9.1
.
@RV3.2 B.Cu
> @C10.1
.
@C20.2 B.Cu
> @R24.1
.
@RV7.3 B.Cu
> 124.7,134.7
#@@CALL
x
@RV7.3 F.Cu
> 124.5,135.9
> 121.8,135.9
v B.Cu
> @R23.2
.
fill
drc
#@@CALL
All four nets are now routed, but DRC still shows two new violations that I haven't fixed or checked.

- **Net-(C9-Pad1):** runs on F.Cu from RV1.2 down to 145,120.6, then through a via to C9.1 on B.Cu.
#@@CALL
?f zone
?n vbias
#@@CALL
undo
drc
#@@CALL
fill
drc
#@@CALL
save
done
