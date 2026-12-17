PROGRAM Main
VAR_EXTERNAL
    Temperature : REAL;
    SteamHeat : REAL;
    CoolerHeat : REAL;
    SteamValve : REAL;
    Cooler : BOOL;
END_VAR
VAR
    Cooling : BOOL;
    AboveSetpoint : TON;
END_VAR

AboveSetpoint(IN := NOT Cooling AND Temperature >= 38.5, PT := T#500ms);
IF AboveSetpoint.Q THEN
    Cooling := TRUE;
ELSIF Temperature <= 37.8 THEN
    Cooling := FALSE;
END_IF;

IF Cooling OR CoolerHeat > 1.0 THEN
    SteamValve := 0.0;
ELSE
    SteamValve := 55.0;
END_IF;
Cooler := Cooling AND SteamHeat <= 1.0;
END_PROGRAM
