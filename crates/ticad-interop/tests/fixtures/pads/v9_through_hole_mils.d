*PADS-LIBRARY-PCB-DECALS-V9*
*REMARK* Written for the T3.103 tests in the layout of the *PARTDECAL* records of the PADS ASCII
*REMARK* format as KiCad's PADS importer reads them. Lengths are in the unit of each decal (mils or mm).

HDR2             I 0 0  4  2 2 1 2
TIMESTAMP 2024.01.01.00.00.00
CLOSED 5   10 1 26
-60 -60
160 -60
160 60
-60 60
-60 -60
OPEN   2   8 21
-50 30
150 30
OPEN   3   10 26
-60 40
-60 100 1800 -900 -60 40 60 160
0 160
CIRCLE 2   8 0 26
100 -100
140 -100
0 -150 90.000 26 40 4 N LEFT UP
Regular <Romansim Stroke Font>
PIN1
VALUE    0 -80  0.000 1 50 5 N CENTER CENTER
Regular <Romansim Stroke Font>
Ref.Des.
VALUE    0 200  0.000 1 50 5 N LEFT DOWN
Regular <Romansim Stroke Font>
Part Type
T0 0 0 0 1
T100 0 100 0 2
PAD 0 3
-2 60 R 32 P
-1 60 R
0 60 R
PAD 1 3
-2 60 S 0 32 P
-1 60 S 0
0 60 S 0

JACK             I 0 0  0  3 3 0 0
T0 0 0 0 1
T200 0 200 0 2
T400 0 400 0 3
PAD 1 3
-2 60 OF 90.000 120 20 40 P
-1 60 OF 90.000 120 20
0 60 OF 90.000 120 20
PAD 2 3
-2 50 RF 0.000 100 0 10 40 N
-1 50 RF 0.000 100 0
0 50 RF 0.000 100 0
PAD 3 1 40 0 80 0
-2 60 R

LOSSY            M 0 0  2  2 2 0 2
KPTCLS 3   0.1 26 PRHVTAB
0 0
1 0
1 1
OPEN   2   0.1 77
0 0
1 1
VALUE    0 1  0.000 1 1 0.1 N LEFT UP
Regular <Romansim Stroke Font>
Ref.Des.
VALUE    0 2  0.000 1 1 0.1 N LEFT UP
Regular <Romansim Stroke Font>
Mfr
T0 0 0 0 1
T1 0 1 0 2
PAD 0 1
-2 1 XYZ
PAD 2 1
-2 1 S -0.2 0
this line is not a decal record

BOTTOM           M 0 0  0  1 1 0 0
T0 0 0 0 1
PAD 0 3
-2 0 R
-1 0 R
0 1.2 R
*END*
