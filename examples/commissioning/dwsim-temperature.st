PROGRAM Main
VAR_EXTERNAL
    Temperature : REAL;
    Level : REAL;
    Heater : REAL;
    Mixer : BOOL;
END_VAR
VAR
    EnableDelay : TON;
END_VAR

EnableDelay(IN := Level > 15.0, PT := T#1s);
Mixer := EnableDelay.Q;
IF EnableDelay.Q AND Temperature < 20.08 THEN
    Heater := 100.0;
ELSE
    Heater := 0.0;
END_IF;
END_PROGRAM
