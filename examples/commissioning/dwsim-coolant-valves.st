PROGRAM Main
VAR_EXTERNAL
    Elapsed : REAL;
    ValveA : REAL;
    ValveB : REAL;
END_VAR

IF Elapsed < 2.0 THEN
    ValveA := 100.0;
ELSIF Elapsed < 4.0 THEN
    ValveA := 50.0;
ELSIF Elapsed < 8.0 THEN
    ValveA := 0.0;
ELSE
    ValveA := 100.0;
END_IF;

IF Elapsed >= 6.0 AND Elapsed < 9.0 THEN
    ValveB := 0.0;
ELSE
    ValveB := 100.0;
END_IF;
END_PROGRAM
