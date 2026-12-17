PROGRAM Main
VAR_EXTERNAL
    Ready : BOOL;
    Temperature : REAL;
    Level : REAL;
    Heater : REAL;
    Mixer : BOOL;
END_VAR
VAR
    EnableDelay : TON;
END_VAR

EnableDelay(IN := Ready AND Level > 15.0, PT := T#1s);
Mixer := Ready AND EnableDelay.Q;
IF Mixer AND Temperature < 20.08 THEN
    Heater := 100.0;
ELSE
    Heater := 0.0;
END_IF;
END_PROGRAM
