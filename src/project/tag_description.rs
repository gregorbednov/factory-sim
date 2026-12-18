use serde::Serialize;

use super::{
    PartKind,
    media::{AirDevice, GlycolDevice, SteamDevice},
};
use crate::production::Equipment as EquipmentKind;

#[derive(Clone, Copy, Debug, Serialize)]
pub struct TagDescription {
    pub en: &'static str,
    pub ru: &'static str,
}

pub(super) fn describe(kind: Option<&PartKind>, role: &str) -> TagDescription {
    if let Some(PartKind::Equipment { equipment, .. }) = kind
        && let Some(tag) = super::catalog_tags::definitions(*equipment)
            .iter()
            .find(|tag| tag.role == role)
    {
        return tag.description;
    }
    use PartKind::*;
    let (en, ru) = match (kind, role) {
        (None, "running") => (
            "True while the simulation is running.",
            "Истина, пока симуляция запущена.",
        ),
        (None, "time") => (
            "Simulated seconds elapsed since reset.",
            "Секунды модельного времени с последнего сброса.",
        ),
        (Some(Conveyor { .. }), "enabled") => (
            "Allows the conveyor belt to drive parcels.",
            "Разрешает ленте конвейера перемещать изделия.",
        ),
        (Some(Emitter { .. }), "enabled") => (
            "Allows the source to generate new items.",
            "Разрешает источнику подавать новые изделия.",
        ),
        (Some(Remover { .. }), "enabled") => (
            "Allows the remover to take items within its zone.",
            "Разрешает съёмнику удалять изделия из рабочей зоны.",
        ),
        (
            Some(Steam {
                device: SteamDevice::Trap { .. },
                ..
            }),
            "enabled",
        ) => (
            "Allows the steam trap to discharge condensate.",
            "Разрешает конденсатоотводчику сливать конденсат.",
        ),
        (
            Some(Glycol {
                device: GlycolDevice::Pump { .. },
                ..
            }),
            "enabled",
        ) => (
            "Enables circulation by the glycol pump.",
            "Включает циркуляцию гликоля насосом.",
        ),
        (
            Some(Glycol {
                device: GlycolDevice::Cooler { .. },
                ..
            }),
            "enabled",
        ) => (
            "Enables cooling in the glycol cooler.",
            "Включает отвод тепла в охладителе гликоля.",
        ),
        (
            Some(Air {
                device: AirDevice::Source { .. },
                ..
            }),
            "enabled",
        ) => (
            "Enables the source to supply compressed air.",
            "Включает подачу сжатого воздуха из источника.",
        ),
        (_, "target_speed") => (
            "Requested belt speed in m/s. A negative value reverses the belt.",
            "Уставка скорости ленты, м/с. Отрицательное значение задаёт обратный ход.",
        ),
        (_, "speed") => (
            "Actual longitudinal belt speed in m/s.",
            "Фактическая продольная скорость ленты, м/с.",
        ),
        (Some(Air { .. }), "extend") => (
            "Switches the valve to supply the cylinder. False switches it to exhaust.",
            "Переключает клапан на подачу воздуха в цилиндр. Ложь переключает клапан на выпуск.",
        ),
        (_, "extend") => (
            "Commands the pusher to extend. False commands retraction.",
            "Команда выдвижения толкателя. Ложь задаёт втягивание.",
        ),
        (
            Some(Equipment {
                equipment: EquipmentKind::Turntable,
                ..
            }),
            "limit_90",
        ) => (
            "The turntable has reached its 90° limit.",
            "Поворотный стол достиг положения 90°.",
        ),
        (
            Some(Equipment {
                equipment: EquipmentKind::Turntable,
                ..
            }),
            "limit_0",
        ) => (
            "The turntable has reached its 0° limit.",
            "Поворотный стол достиг положения 0°.",
        ),
        (
            Some(Equipment {
                equipment: EquipmentKind::Turntable,
                ..
            }),
            "front",
        ) => (
            "An item is detected at the front of the rotating table.",
            "На переднем датчике поворотного стола обнаружено изделие.",
        ),
        (
            Some(Equipment {
                equipment: EquipmentKind::Turntable,
                ..
            }),
            "back",
        ) => (
            "An item is detected at the rear of the rotating table.",
            "На заднем датчике поворотного стола обнаружено изделие.",
        ),
        (_, "front") => (
            "The moving rod has reached the extended limit.",
            "Шток достиг крайнего выдвинутого положения.",
        ),
        (_, "back") => (
            "The moving rod has reached the retracted limit.",
            "Шток достиг крайнего втянутого положения.",
        ),
        (Some(Equipment { .. }), "position") => (
            "Actual lift height above the lowered position, in metres.",
            "Фактическая высота подъёма над нижним положением, м.",
        ),
        (_, "position") => (
            "Actual rod extension from its retracted position, in metres.",
            "Фактический ход штока от втянутого положения, м.",
        ),
        (_, "detected") => (
            "An item is within the sensor's detection range.",
            "Изделие находится в зоне обнаружения датчика.",
        ),
        (_, "distance") => (
            "Distance to the detected item, in metres. With no detection, reports the maximum range.",
            "Расстояние до изделия, м. Без обнаружения показывает предел дальности.",
        ),
        (_, "distance_v") => (
            "Distance signal scaled to 0–10 V, with 10 V at maximum range.",
            "Сигнал расстояния 0–10 В, где 10 В соответствует пределу дальности.",
        ),
        (Some(Remover { .. }), "count") => (
            "Total number of items removed since reset.",
            "Число изделий, снятых с начала прогона.",
        ),
        (_, "count") => (
            "Total number of items emitted since reset.",
            "Число изделий, поданных с начала прогона.",
        ),
        (_, "spawn_blocked") => (
            "The source cannot place the next item because its spawn zone is occupied.",
            "Источник не может разместить следующее изделие, потому что зона подачи занята.",
        ),
        (_, "skipped") => (
            "Number of emission attempts skipped by the feed recipe.",
            "Число попыток подачи, пропущенных по рецепту.",
        ),
        (_, "recipe_error") => (
            "The current recipe produced invalid probabilities for choosing an item.",
            "Текущий рецепт выдал недопустимые вероятности выбора изделия.",
        ),
        (_, "forward") => (
            "Drives the equipment in its forward transport direction.",
            "Включает транспортировку в прямом направлении механизма.",
        ),
        (_, "reverse") => (
            "Drives the equipment in its reverse transport direction.",
            "Включает транспортировку в обратном направлении механизма.",
        ),
        (_, "left") => (
            "Raises the transfer chains and moves the load to the left.",
            "Поднимает цепи перегружателя и перемещает груз влево.",
        ),
        (_, "right") => (
            "Raises the transfer chains and moves the load to the right.",
            "Поднимает цепи перегружателя и перемещает груз вправо.",
        ),
        (_, "raise") => (
            "Commands the stop blade to rise into the transport path.",
            "Команда поднять стопор на пути изделия.",
        ),
        (
            Some(Equipment {
                equipment: EquipmentKind::ChainTransfer,
                ..
            }),
            "raised",
        ) => (
            "The transfer chains are raised.",
            "Цепи перегружателя подняты.",
        ),
        (_, "raised") => (
            "The stop blade is in the raised position.",
            "Стопор находится в верхнем положении.",
        ),
        (_, "speed_v") => (
            "Requested conveyor speed as a signed voltage from −10 to +10 V.",
            "Уставка скорости конвейера напряжением от −10 до +10 В.",
        ),
        (_, "weight_kg") => (
            "Total supported mass on the conveyor scale, in kg.",
            "Суммарная масса изделий, опирающихся на платформу весов, кг.",
        ),
        (_, "weight_v") => (
            "Scale output in volts. 10 V corresponds to the configured capacity.",
            "Выход весов в вольтах. 10 В соответствует настроенному пределу взвешивания.",
        ),
        (_, "staff_present") => (
            "A worker overlaps the curtain opening. Monitoring only, no automatic stop.",
            "Сотрудник в проёме завесы. Только контроль присутствия, без автоматической остановки.",
        ),
        (_, "aligned") => (
            "The emitter and receiver of the light curtain are aligned.",
            "Излучатель и приёмник световой завесы совмещены.",
        ),
        (_, "beam_1") => (
            "Light curtain beam 1 is blocked.",
            "Луч 1 световой завесы перекрыт.",
        ),
        (_, "beam_2") => (
            "Light curtain beam 2 is blocked.",
            "Луч 2 световой завесы перекрыт.",
        ),
        (_, "beam_3") => (
            "Light curtain beam 3 is blocked.",
            "Луч 3 световой завесы перекрыт.",
        ),
        (_, "beam_4") => (
            "Light curtain beam 4 is blocked.",
            "Луч 4 световой завесы перекрыт.",
        ),
        (_, "beam_5") => (
            "Light curtain beam 5 is blocked.",
            "Луч 5 световой завесы перекрыт.",
        ),
        (_, "beam_6") => (
            "Light curtain beam 6 is blocked.",
            "Луч 6 световой завесы перекрыт.",
        ),
        (_, "beam_7") => (
            "Light curtain beam 7 is blocked.",
            "Луч 7 световой завесы перекрыт.",
        ),
        (_, "beam_8") => (
            "Light curtain beam 8 is blocked.",
            "Луч 8 световой завесы перекрыт.",
        ),
        (_, "mask") => (
            "Bit mask of blocked light curtain beams. Bit 0 is beam 1.",
            "Битовая маска перекрытых лучей. Бит 0 соответствует лучу 1.",
        ),
        (_, "value_v") => (
            "Number of blocked light curtain beams, scaled at 1.25 V per beam.",
            "Число перекрытых лучей световой завесы в пересчёте по 1,25 В на луч.",
        ),
        (_, "red") => (
            "Turns on the red section of the stack light.",
            "Включает красную секцию сигнальной колонны.",
        ),
        (_, "yellow") => (
            "Turns on the yellow section of the stack light.",
            "Включает жёлтую секцию сигнальной колонны.",
        ),
        (_, "green") => (
            "Turns on the green section of the stack light.",
            "Включает зелёную секцию сигнальной колонны.",
        ),
        (_, "open") => (
            "Commands the safety door to open. False commands closure.",
            "Команда открыть защитную дверь. Ложь задаёт закрытие.",
        ),
        (_, "closed") => (
            "The safety door is fully closed.",
            "Защитная дверь полностью закрыта.",
        ),
        (_, "obstructed") => (
            "An item obstructs the closing safety door.",
            "Изделие мешает закрытию защитной двери.",
        ),
        (_, "turn") => (
            "Commands the table to 90°. False commands 0°.",
            "Команда повернуть стол на 90°. Ложь задаёт положение 0°.",
        ),
        (
            Some(Equipment {
                equipment: EquipmentKind::Turntable,
                ..
            }),
            "angle",
        ) => (
            "Actual turntable angle in degrees.",
            "Фактический угол поворотного стола, градусы.",
        ),
        (
            Some(Equipment {
                equipment: EquipmentKind::SafetyDoor,
                ..
            }),
            "angle",
        ) => (
            "Actual safety door opening angle in degrees.",
            "Фактический угол открытия защитной двери, градусы.",
        ),
        (_, "angle") => (
            "Actual gripper rotation angle in degrees.",
            "Фактический угол поворота захвата, градусы.",
        ),
        (_, "start") => (
            "A rising edge starts the equipment cycle or program.",
            "Положительный фронт запускает цикл или программу механизма.",
        ),
        (_, "stop") => (
            "Stops the equipment cycle or program while asserted.",
            "Останавливает цикл или программу механизма, пока сигнал активен.",
        ),
        (Some(Robot { .. }), "reset") => (
            "Resets the robot program or automatic unloading task.",
            "Сбрасывает программу робота или задание автоматической выгрузки.",
        ),
        (_, "reset") => (
            "A rising edge clears a latched machine emergency stop after the emergency command is released.",
            "Положительный фронт снимает фиксацию аварийной остановки после снятия аварийной команды.",
        ),
        (_, "emergency") => (
            "Latches the machine emergency stop.",
            "Фиксирует аварийную остановку станка.",
        ),
        (Some(Staff { .. }), "busy") => (
            "The worker is supervising equipment or assigned to setup or repair.",
            "Сотрудник контролирует обработку или назначен на переналадку либо ремонт.",
        ),
        (_, "busy") => (
            "The station is setting up, processing a part or assembling components.",
            "Станция проходит переналадку, обрабатывает деталь или собирает компоненты.",
        ),
        (_, "fault") => (
            "The station has a fault that requires repair.",
            "На станции возник отказ, требующий ремонта.",
        ),
        (_, "input_error") => (
            "The input contains an item that the station cannot currently accept.",
            "На входе станции находится изделие, которое она не может принять.",
        ),
        (Some(Staff { .. }), "walking") => (
            "The worker is walking to a station or returning.",
            "Сотрудник идёт к станку или возвращается.",
        ),
        (Some(Staff { .. }), "turn_deg") => (
            "Worker rotation relative to the initial direction, degrees.",
            "Поворот сотрудника относительно начального направления, градусы.",
        ),
        (Some(Staff { .. }), "offset_x" | "offset_z") => (
            "Displacement from the initial staff position along the indicated axis, m.",
            "Смещение сотрудника от начального положения по указанной оси, м.",
        ),
        (_, "setting_up") => (
            "Setup is pending or in progress.",
            "Станок ожидает переналадки или проходит её.",
        ),
        (_, "setup_progress") => (
            "Percentage of setup work completed.",
            "Доля выполненной переналадки, %.",
        ),
        (_, "path_blocked") => (
            "No eligible worker on shift can reach the service point.",
            "Дежурные сотрудники нужной квалификации не могут подойти к точке обслуживания.",
        ),
        (_, "waiting_staff") => (
            "Waiting for a worker to arrive for setup or repair.",
            "Ожидание сотрудника для переналадки или ремонта.",
        ),
        (_, "repairing") => (
            "A worker is repairing the station.",
            "Сотрудник ремонтирует станцию.",
        ),
        (_, "waiting_operator") => (
            "The station is waiting for an on-duty operator assigned to its area.",
            "Станция ожидает оператора своего участка на смене.",
        ),
        (_, "waiting_unload") => (
            "A completed part is waiting for the assigned unloading robot.",
            "Готовая деталь ожидает выгрузки назначенным роботом.",
        ),
        (_, "blocked") => (
            "The station cannot place its finished part because the output is occupied.",
            "Станция не может выложить готовую деталь, потому что её выход занят.",
        ),
        (_, "interlock") => (
            "The safety door interlock is preventing operation.",
            "Блокировка защитной двери препятствует работе.",
        ),
        (_, "good_count") => (
            "Number of conforming items delivered to the good output.",
            "Число годных изделий, переданных на выход годной продукции.",
        ),
        (_, "scrap_count") => (
            "Number of rejected items delivered to the reject output.",
            "Число бракованных изделий, переданных на выход брака.",
        ),
        (_, "failure_count") => (
            "Number of station failures recorded since reset.",
            "Число отказов станции с начала прогона.",
        ),
        (_, "waiting_material") => (
            "The assembly station has not collected all required components.",
            "Сборочная станция ещё не собрала все необходимые компоненты.",
        ),
        (_, "material_count") => (
            "Number of components collected for the current assembly.",
            "Число компонентов, собранных для текущей сборки.",
        ),
        (_, "required_count") => (
            "Total component count required for one assembly.",
            "Общее число компонентов, необходимое для одной сборки.",
        ),
        (_, "progress") => (
            "Percentage of the current machining or assembly cycle completed.",
            "Доля текущего цикла обработки или сборки, %.",
        ),
        (_, "repair_progress") => (
            "Percentage of the current repair completed.",
            "Доля выполненного ремонта, %.",
        ),
        (_, "signal") => (
            "Allows a waiting step in the robot program to continue.",
            "Разрешает программе робота продолжить выполнение шага ожидания.",
        ),
        (_, "moving") => (
            "The robot is moving or rotating its gripper.",
            "Робот перемещается или поворачивает захват.",
        ),
        (_, "holding") => (
            "The robot has an item in its gripper.",
            "Робот удерживает изделие в захвате.",
        ),
        (_, "waiting") => (
            "The robot is waiting for a signal, item, or available destination.",
            "Робот ожидает сигнал, изделие или свободное место укладки.",
        ),
        (_, "done") => (
            "The robot program has reached its end.",
            "Робот завершил программу.",
        ),
        (_, "out_of_reach") => (
            "A required unloading pose is outside the robot's working envelope.",
            "Точка траектории выгрузки находится вне рабочей зоны робота.",
        ),
        (_, "step") => (
            "Current robot program step number.",
            "Номер текущего шага программы робота.",
        ),
        (_, "x") => (
            "Actual gripper position along the robot's local X axis, in metres.",
            "Положение захвата по локальной оси X робота, м.",
        ),
        (_, "y") => (
            "Actual gripper position along the robot's local Y axis, in metres.",
            "Положение захвата по локальной оси Y робота, м.",
        ),
        (_, "z") => (
            "Actual gripper position along the robot's local Z axis, in metres.",
            "Положение захвата по локальной оси Z робота, м.",
        ),
        (_, "on_duty") => (
            "The staff member is on shift according to the model calendar.",
            "Сотрудник находится на смене по модельному календарю.",
        ),
        (_, "mixer_on") => ("Switches on the tank agitator.", "Включает мешалку бака."),
        (_, "heater_pct" | "power_pct") => (
            "Requested fraction of rated heater power, in percent.",
            "Уставка мощности нагревателя, % от номинала.",
        ),
        (_, "drain_l_s") => (
            "Requested discharge from the standalone tank, in L/s.",
            "Уставка расхода на выходе из автономного резервуара, л/с.",
        ),
        (_, "feed_l_s") => (
            "Requested water circulation through the standalone tank, in L/s.",
            "Уставка протока воды через автономный бак, л/с.",
        ),
        (Some(WaterInstrument { .. }), "temperature_c") => (
            "Measured water temperature at the instrument, in °C.",
            "Температура воды в точке измерения, °C.",
        ),
        (_, "temperature_c") => (
            "Temperature of the water in the tank, in °C.",
            "Температура воды в баке, °C.",
        ),
        (_, "heater_actual_w" | "power_w") => (
            "Power actually transferred by the heater, in watts.",
            "Фактически передаваемая мощность нагревателя, Вт.",
        ),
        (_, "heater_blocked") => (
            "The tank model is preventing heater operation under the current conditions.",
            "Текущие условия в баке блокируют работу нагревателя.",
        ),
        (_, "level_pct") => (
            "Volume of water as a percentage of tank capacity.",
            "Объём воды в процентах от вместимости бака.",
        ),
        (_, "inflow_l_s") => (
            "Water flow entering the tank, in L/s.",
            "Расход воды на входе в бак, л/с.",
        ),
        (_, "outflow_l_s") => (
            "Water flow leaving the tank, in L/s.",
            "Расход воды на выходе из бака, л/с.",
        ),
        (_, "target_l_s") => (
            "Requested pump flow at zero head, in L/s. Actual flow depends on circuit resistance.",
            "Уставка подачи насоса при нулевом напоре, л/с. Фактическая подача зависит от сопротивления контура.",
        ),
        (_, "reset_fault") => (
            "A rising edge clears the pump fault and accumulated wear.",
            "Положительный фронт сбрасывает отказ насоса и накопленный износ.",
        ),
        (_, "failed") => (
            "Accumulated wear has reached the pump failure threshold.",
            "Накопленный износ достиг порога отказа насоса.",
        ),
        (_, "wear_pct") => (
            "Accumulated pump wear as a percentage of its failure threshold.",
            "Накопленный износ насоса в процентах от порога отказа.",
        ),
        (_, "failures") => (
            "Number of pump failures recorded since reset.",
            "Число зарегистрированных отказов насоса с начала прогона.",
        ),
        (_, "opening_pct") => (
            "Requested valve opening. 0% is closed and 100% is fully open.",
            "Уставка открытия клапана. 0% соответствует закрытию, 100% соответствует полному открытию.",
        ),
        (_, "pressure_kpa") => (
            "Water pressure at the instrument, in kPa.",
            "Давление воды в точке измерения, кПа.",
        ),
        (_, "replace") => (
            "A rising edge replaces the filter cartridge and clears its accumulated loading.",
            "Положительный фронт заменяет картридж фильтра и сбрасывает накопленное загрязнение.",
        ),
        (_, "loading_pct") => (
            "Captured contaminants as a percentage of the filter's capacity.",
            "Количество задержанных загрязнений в процентах от ёмкости фильтра.",
        ),
        (_, "pressure_drop_kpa") => (
            "Pressure loss across the filter, in kPa.",
            "Потеря давления на фильтре, кПа.",
        ),
        (_, "inlet_dirt_mg_l") => (
            "Contaminant concentration upstream of the filter, in mg/L.",
            "Концентрация загрязнений перед фильтром, мг/л.",
        ),
        (_, "water_out_temperature_c") => (
            "Temperature of heated water leaving the steam heat exchanger, in °C.",
            "Температура нагретой воды на выходе парового теплообменника, °C.",
        ),
        (_, "steam_pressure_kpa_abs") => (
            "Absolute steam condensation pressure inside the heat exchanger, in kPa.",
            "Абсолютное давление конденсации пара в теплообменнике, кПа.",
        ),
        (_, "steam_flow_kg_s") => (
            "Steam mass flow to the heat exchanger, in kg/s.",
            "Массовый расход пара в теплообменник, кг/с.",
        ),
        (_, "condensate_flow_kg_s") => (
            "Condensate mass flow leaving the heat exchanger, in kg/s.",
            "Массовый расход конденсата на выходе теплообменника, кг/с.",
        ),
        (_, "condensate_level_pct") => (
            "Condensate level in the heat exchanger, in percent.",
            "Уровень конденсата в теплообменнике, %.",
        ),
        (_, "condensate_high") => (
            "Condensate level has reached the configured high-level threshold.",
            "Конденсат достиг установленного порога высокого уровня.",
        ),
        (Some(WaterHeatExchanger { steam: Some(_), .. }), "heat_w") => (
            "Heat transferred from condensing steam to water, in watts.",
            "Тепловая мощность, передаваемая от конденсирующегося пара воде, Вт.",
        ),
        (_, "heat_w") => (
            "Heat transferred to the second circuit, in watts. Negative values indicate heat transfer in the opposite direction.",
            "Тепловая мощность во второй контур, Вт. Отрицательное значение означает обратное направление теплопередачи.",
        ),
        (_, "outlet_2_temperature_c") => (
            "Liquid temperature at the heat exchanger's second outlet, in °C.",
            "Температура жидкости на втором выходе теплообменника, °C.",
        ),
        (_, "outlet_2_dirt_mg_l") => (
            "Contaminant concentration at the heat exchanger's second outlet, in mg/L.",
            "Концентрация загрязнений на втором выходе теплообменника, мг/л.",
        ),
        (_, "fill") => (
            "Enables dispensing liquid into a container at the filling station.",
            "Разрешает подачу жидкости в ёмкость на посту розлива.",
        ),
        (_, "target_l") => (
            "Requested fill volume per container, in litres.",
            "Заданная доза на одну ёмкость, л.",
        ),
        (_, "container_present") => (
            "A container is within the filling zone.",
            "В зоне розлива находится ёмкость.",
        ),
        (_, "filled_l") => (
            "Volume already dispensed into the current container, in litres.",
            "Объём жидкости, уже поданный в текущую ёмкость, л.",
        ),
        (_, "dose_done") => (
            "The current container has reached the target dose.",
            "Текущая ёмкость получила заданную дозу.",
        ),
        (_, "backpressure_high") => (
            "The pressure difference is too low for the steam trap to drain condensate.",
            "Перепада давления недостаточно для отвода конденсата.",
        ),
        (_, "flow_kg_s") => (
            "Actual steam or condensate mass flow through this device, in kg/s.",
            "Фактический массовый расход пара или конденсата через устройство, кг/с.",
        ),
        (_, "supply_temperature_c") => (
            "Temperature of glycol supplied by the buffer tank, in °C.",
            "Температура гликоля на подаче из буферной ёмкости, °C.",
        ),
        (_, "return_temperature_c") => (
            "Temperature of glycol returning to the buffer tank, in °C.",
            "Температура гликоля на возврате в буферную ёмкость, °C.",
        ),
        (_, "heat_removed_w") => (
            "Heat removed from glycol by the cooler, in watts.",
            "Тепловая мощность, отводимая охладителем от гликоля, Вт.",
        ),
        (_, "mass_flow_g_s") => (
            "Actual mass flow of air through the device, in g/s.",
            "Фактический массовый расход воздуха через устройство, г/с.",
        ),
        (_, "exhaust_flow_g_s") => (
            "Mass flow of air through the valve's exhaust, in g/s.",
            "Массовый расход воздуха на выпуске клапана, г/с.",
        ),
        (
            Some(Air {
                device: AirDevice::Receiver { .. },
                ..
            }),
            "pressure_kpa_abs",
        ) => (
            "Absolute air pressure in the receiver, in kPa.",
            "Абсолютное давление воздуха в ресивере, кПа.",
        ),
        (_, "pressure_kpa_abs") => (
            "Absolute air pressure in the cylinder chamber, in kPa.",
            "Абсолютное давление воздуха в рабочей полости цилиндра, кПа.",
        ),
        (Some(Glycol { .. }), "flow_l_s") => (
            "Actual volumetric flow of glycol through the device, in L/s.",
            "Фактический объёмный расход гликоля через устройство, л/с.",
        ),
        (_, "flow_l_s") => (
            "Actual water flow at the primary outlet, or at the inlet for a device without an outlet, in L/s.",
            "Фактический расход воды на основном выходе, а у устройства без выхода на входе, л/с.",
        ),
        (_, "dirt_mg_l") => (
            "Water contaminant concentration in the device's reported stream, in mg/L.",
            "Концентрация загрязнений в отслеживаемом потоке воды, мг/л.",
        ),
        (_, "liquid_temp_c") => (
            "Water temperature in the device's reported stream, in °C.",
            "Температура воды в отслеживаемом потоке, °C.",
        ),
        (_, "branch_1_l_s") => (
            "Coolant flow through the first branch port, in L/s.",
            "Расход теплоносителя через порт первой ветви, л/с.",
        ),
        (_, "branch_2_l_s") => (
            "Coolant flow through the second branch port, in L/s.",
            "Расход теплоносителя через порт второй ветви, л/с.",
        ),
        (_, "outlet_1_l_s") => (
            "Water flow through the first outlet, in L/s.",
            "Расход воды через первый выход, л/с.",
        ),
        (_, "outlet_2_l_s") => (
            "Water flow through the second outlet, in L/s.",
            "Расход воды через второй выход, л/с.",
        ),
        _ => unreachable!("missing description for tag role {role}"),
    };
    TagDescription { en, ru }
}
