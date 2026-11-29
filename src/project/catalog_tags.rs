use crate::production::{
    Equipment,
    catalog::{CRANE_SLOTS, PALLET_SLOTS, lift_stroke},
};

use super::{Direction, Value, tag_description::TagDescription};

pub(super) struct Definition {
    pub role: &'static str,
    pub label: &'static str,
    pub direction: Direction,
    pub default: Value,
    pub description: TagDescription,
}

impl Definition {
    pub fn range(&self, size: [f32; 3]) -> Option<[f32; 2]> {
        match self.role {
            "lift_target_m" | "lift_height_m" => Some([0.0, lift_stroke(size[1])]),
            "crane_slot" => Some([1.0, CRANE_SLOTS as f32]),
            "pallet_count" => Some([0.0, PALLET_SLOTS as f32]),
            _ => None,
        }
    }
}

macro_rules! tags {
    ($(($role:literal, $label:literal, $direction:ident, $default:expr, $en:literal, $ru:literal)),* $(,)?) => {
        &[$(Definition {
            role: $role,
            label: $label,
            direction: Direction::$direction,
            default: $default,
            description: TagDescription { en: $en, ru: $ru },
        }),*]
    };
}

pub(super) fn definitions(equipment: Equipment) -> &'static [Definition] {
    use Value::{Bool, Float, Int};
    match equipment {
        Equipment::RfidReader => tags![
            (
                "rfid_present",
                "RFID tag present",
                Sensor,
                Bool(false),
                "A readable RFID tag is in the antenna field.",
                "В поле антенны есть доступная для чтения RFID-метка."
            ),
            (
                "rfid_uid",
                "RFID identifier",
                Sensor,
                Int(0),
                "Unique number of the item in this simulation run. Zero means no read.",
                "Уникальный номер изделия в текущем прогоне. Ноль означает отсутствие чтения."
            ),
            (
                "rfid_word",
                "RFID memory word",
                Sensor,
                Int(0),
                "Current signed integer stored on the detected tag. Zero when no tag is in range.",
                "Знаковое целое, записанное в память обнаруженной метки. При отсутствии метки возвращается ноль."
            ),
            (
                "rfid_write_word",
                "RFID word to write",
                Actuator,
                Int(0),
                "Signed integer to store on the detected tag when the write command rises.",
                "Знаковое целое для записи в обнаруженную метку по фронту команды."
            ),
            (
                "rfid_write",
                "Write RFID memory",
                Actuator,
                Bool(false),
                "A rising edge writes the supplied word to the tag currently in the antenna field.",
                "По положительному фронту записывает заданное слово в метку, находящуюся в поле антенны."
            ),
            (
                "rfid_write_ok",
                "RFID write succeeded",
                Sensor,
                Bool(false),
                "Result of the last write request. True means a tag was present and accepted the word.",
                "Результат последнего запроса записи. Истина означает, что метка была в поле антенны и слово записано."
            ),
        ],
        Equipment::VisionSensor => tags![
            (
                "vision_present",
                "Vision item present",
                Sensor,
                Bool(false),
                "An item intersects the inspection field in front of the sensor.",
                "Изделие находится в зоне осмотра перед датчиком."
            ),
            (
                "vision_class",
                "Vision product class",
                Sensor,
                Int(0),
                "Product code of the detected item. Zero means no item and 1 means an untyped load.",
                "Код типа обнаруженного изделия. Ноль означает отсутствие изделия, 1 — груз без заданного типа."
            ),
            (
                "vision_depth_m",
                "Vision depth (m)",
                Sensor,
                Float(0.0),
                "Detected item's nominal dimension along its own longitudinal axis, in metres.",
                "Номинальный размер изделия вдоль его продольной оси, м."
            ),
            (
                "vision_height_m",
                "Vision height (m)",
                Sensor,
                Float(0.0),
                "Detected item's nominal height in metres. Zero when no item is detected.",
                "Номинальная высота обнаруженного изделия, м. При отсутствии изделия возвращается ноль."
            ),
            (
                "vision_width_m",
                "Vision width (m)",
                Sensor,
                Float(0.0),
                "Detected item's nominal dimension along its own transverse axis, in metres.",
                "Номинальный поперечный размер обнаруженного изделия, м."
            ),
            (
                "vision_scrap",
                "Vision reject detected",
                Sensor,
                Bool(false),
                "The detected item was marked as scrap by the simulated production process.",
                "Обнаруженное изделие помечено как брак моделью производства."
            ),
        ],
        Equipment::Encoder => tags![
            (
                "encoder_reset",
                "Zero encoder",
                Actuator,
                Bool(false),
                "A rising edge zeros the count and both quadrature channels.",
                "Положительный фронт обнуляет счётчик и оба квадратурных канала."
            ),
            (
                "encoder_connected",
                "Encoder mounted",
                Sensor,
                Bool(false),
                "The shaft encoder is within mounting distance of a belt or driven roller conveyor.",
                "Энкодер установлен достаточно близко к ленточному или приводному роликовому конвейеру."
            ),
            (
                "encoder_count",
                "Encoder count",
                Sensor,
                Int(0),
                "Signed travel count since reset, one count per 25 mm of conveyor motion.",
                "Знаковый счётчик перемещения с момента сброса, один отсчёт на 25 мм хода конвейера."
            ),
            (
                "encoder_a",
                "Encoder channel A",
                Sensor,
                Bool(false),
                "Channel A of the quadrature sequence. It leads channel B during forward motion.",
                "Канал A квадратурного сигнала. При прямом ходе опережает канал B."
            ),
            (
                "encoder_b",
                "Encoder channel B",
                Sensor,
                Bool(false),
                "Channel B of the quadrature sequence. It leads channel A during reverse motion.",
                "Канал B квадратурного сигнала. При обратном ходе опережает канал A."
            ),
            (
                "encoder_speed",
                "Encoder speed (m/s)",
                Sensor,
                Float(0.0),
                "Signed surface speed of the coupled conveyor, in metres per second.",
                "Знаковая скорость рабочей поверхности связанного конвейера, м/с."
            ),
        ],
        Equipment::Elevator => tags![
            (
                "lift_target_m",
                "Lift setpoint (m)",
                Actuator,
                Float(0.0),
                "Requested deck elevation above the lower stop, in metres.",
                "Заданная высота подъёма платформы над нижним положением, м."
            ),
            (
                "lift_forward",
                "Lift rollers forward",
                Actuator,
                Bool(false),
                "Runs the platform rollers along local +X while the lift is at its target.",
                "Включает ролики платформы вдоль локальной +X, когда лифт достиг уставки."
            ),
            (
                "lift_reverse",
                "Lift rollers reverse",
                Actuator,
                Bool(false),
                "Runs the platform rollers along local −X while the lift is at its target.",
                "Включает ролики платформы вдоль локальной −X, когда лифт достиг уставки."
            ),
            (
                "lift_height_m",
                "Lift elevation (m)",
                Sensor,
                Float(0.0),
                "Current deck elevation above the lower stop, in metres.",
                "Текущая высота платформы над нижним положением, м."
            ),
            (
                "lift_lower",
                "Lift at lower limit",
                Sensor,
                Bool(true),
                "The platform has reached its lowest travel limit.",
                "Платформа достигла нижнего предела хода."
            ),
            (
                "lift_upper",
                "Lift at upper limit",
                Sensor,
                Bool(false),
                "The platform has reached its highest travel limit.",
                "Платформа достигла верхнего предела хода."
            ),
            (
                "lift_moving",
                "Lift moving",
                Sensor,
                Bool(false),
                "The platform is moving vertically toward the requested elevation.",
                "Платформа движется по вертикали к заданной высоте."
            ),
            (
                "lift_loaded",
                "Lift load present",
                Sensor,
                Bool(false),
                "A load is resting on or immediately above the elevator platform.",
                "На платформе лифта или непосредственно над ней находится груз."
            ),
        ],
        Equipment::Palletizer => tags![
            (
                "pallet_place",
                "Place next box",
                Actuator,
                Bool(false),
                "A rising edge requests moving one box from the infeed onto the pallet.",
                "По положительному фронту запрашивает перенос одной коробки с приёмного места на паллету."
            ),
            (
                "pallet_convey",
                "Discharge pallet",
                Actuator,
                Bool(false),
                "Runs the pallet deck forward while the gantry is idle.",
                "Включает прямой ход роликов паллеты, когда укладчик свободен."
            ),
            (
                "pallet_present",
                "Pallet present",
                Sensor,
                Bool(false),
                "A pallet is aligned on the loading deck.",
                "Паллета находится в рабочем положении на загрузочной платформе."
            ),
            (
                "pallet_input",
                "Palletizer box present",
                Sensor,
                Bool(false),
                "An unclaimed box is in the palletizer's infeed pickup zone.",
                "В зоне захвата на входе паллетайзера есть свободная коробка."
            ),
            (
                "pallet_busy",
                "Palletizer busy",
                Sensor,
                Bool(false),
                "The gantry is moving a box or waiting to place it safely.",
                "Укладчик переносит коробку или ожидает освобождения места для её установки."
            ),
            (
                "pallet_blocked",
                "Palletizer blocked",
                Sensor,
                Bool(false),
                "A placement request is unavailable or its destination is obstructed.",
                "Запрошенная укладка невозможна или место установки занято препятствием."
            ),
            (
                "pallet_full",
                "Pallet loaded",
                Sensor,
                Bool(false),
                "The current pallet has filled all eight positions in its two layers.",
                "На текущей паллете заполнены все восемь мест в двух слоях."
            ),
            (
                "pallet_count",
                "Boxes on pallet",
                Sensor,
                Int(0),
                "Number of boxes placed on the pallet currently at the loading station.",
                "Число коробок, уложенных на паллету, которая находится на станции."
            ),
        ],
        Equipment::StackerCrane => tags![
            (
                "crane_slot",
                "Rack slot",
                Actuator,
                Int(1),
                "Requested rack slot from 1 to 9, numbered left to right on each level, starting at the bottom.",
                "Номер ячейки от 1 до 9. На каждом ярусе ячейки нумеруются слева направо, начиная с нижнего яруса."
            ),
            (
                "crane_store",
                "Store rack load",
                Actuator,
                Bool(false),
                "A rising edge requests carrying a load from the exchange deck to the selected empty rack slot.",
                "Положительный фронт запрашивает перенос груза с площадки обмена в выбранную свободную ячейку."
            ),
            (
                "crane_retrieve",
                "Retrieve rack load",
                Actuator,
                Bool(false),
                "A rising edge requests carrying the load in the selected slot back to the exchange deck.",
                "Положительный фронт запрашивает возврат груза из выбранной ячейки на площадку обмена."
            ),
            (
                "crane_io_present",
                "Exchange deck occupied",
                Sensor,
                Bool(false),
                "A load is present on the crane's input/output deck.",
                "На площадке приёма и выдачи крана находится груз."
            ),
            (
                "crane_slot_occupied",
                "Selected rack slot occupied",
                Sensor,
                Bool(false),
                "The rack slot selected by the current slot command contains a load.",
                "В ячейке стеллажа, выбранной текущей командой, находится груз."
            ),
            (
                "crane_busy",
                "Stacker crane busy",
                Sensor,
                Bool(false),
                "A store or retrieve job is in progress.",
                "Кран выполняет задание хранения или выдачи груза."
            ),
            (
                "crane_blocked",
                "Stacker crane blocked",
                Sensor,
                Bool(false),
                "The last request could not start or an obstruction is blocking the current job.",
                "Последний запрос невозможно запустить или препятствие блокирует текущее задание."
            ),
            (
                "crane_col_m",
                "Crane carriage X (m)",
                Sensor,
                Float(0.0),
                "Horizontal carriage position relative to the station origin, in metres.",
                "Горизонтальная координата каретки от начала координат станции, м."
            ),
            (
                "crane_lift_m",
                "Crane carriage Y (m)",
                Sensor,
                Float(0.0),
                "Height of the carriage relative to the station origin, in metres.",
                "Высота каретки от начала координат станции, м."
            ),
            (
                "crane_fork_m",
                "Crane fork Z (m)",
                Sensor,
                Float(0.0),
                "Lateral fork position relative to the station origin, in metres.",
                "Поперечная координата вил от начала координат станции, м."
            ),
        ],
        _ => &[],
    }
}
