use chrono::Weekday;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    English,
    #[default]
    Russian,
}

impl Language {
    pub fn text(self, label: &str) -> &str {
        if self == Self::English {
            return label;
        }

        match label {
            "Language" => "Язык",
            "Unsaved project" => "Проект не сохранён",
            "Run" => "Пуск",
            "Pause" => "Пауза",
            "Step" => "Шаг",
            "Reset" => "Сброс",
            "Settings" => "Настройки",
            "Production" => "Производство",
            "Physical testbed" => "Физический стенд",
            "Production model" => "Модель производства",
            "DES scenario" => "Сценарий DES",
            "DES results" => "Результаты DES",
            "Physical experiment" => "Физический эксперимент",
            "Completed observations" => "Завершённых замеров",
            "Incomplete observations" => "Незавершённых",
            "Traced transfers" => "Передач в журнале",
            "Accepted transfers" => "Подтверждено приёмом",
            "On time" => "В срок",
            "Deadline missed" => "Срок нарушен",
            "Unknown outcome" => "Исход неизвестен",
            "Before recalculation" => "Передача до пересчёта",
            "After recalculation" => "После пересчёта",
            "Apply observations" => "Применить наблюдения",
            "Calculating…" => "Выполняется расчёт…",
            "Latest files" => "Файлы результата",
            "Output directory" => "Каталог результатов",
            "Save files" => "Сохранить файлы",
            "Open revised scenario" => "Открыть новый сценарий",
            "Files saved" => "Файлы сохранены",
            "Two machines and a buffer" => "Два станка и буфер",
            "Handoff between machines" => "Передача между станками",
            "DES scenario file" => "Файл сценария DES",
            "Scenario opened" => "Сценарий открыт",
            "Validate scenario" => "Проверить сценарий",
            "Run DES" => "Запустить DES",
            "Run a scenario to see the journal." => "Запустите сценарий, чтобы увидеть журнал.",
            "Remaining orders" => "Осталось заданий",
            "Save DES results" => "Сохранить результаты DES",
            "DES summary" => "Сводка DES",
            "Event" => "Событие",
            "Order" => "Задание",
            "Node" => "Узел",
            "Operation" => "Операция",
            "Export transfer assignment" => "Экспорт задания на передачу",
            "Create assignment" => "Создать задание",
            "Source port ID" => "ID порта отправления",
            "Receiving port ID" => "ID порта приёма",
            "Input product ID" => "Тип заготовки",
            "Deadline from readiness, ms" => "Срок от готовности, мс",
            "Operation durations" => "Длительности операций",
            "Material transfer journal" => "Журнал материальных передач",
            "Replay DES assignment" => "Воспроизведение задания DES",
            "Open scene" => "Открытая сцена",
            "Scene file" => "Файл сцены",
            "Handoff scene example" => "Пример передачи",
            "Delay receiving machine" => "Задержать принимающий станок",
            "Optional command file" => "Файл команд (необязательно)",
            "Override assignment file" => "Задание из файла",
            "Horizon, ticks" => "Горизонт, такты",
            "Seeds separated by commas" => "Seed через запятую",
            "Run experiment" => "Запустить эксперимент",
            "Transfer recalculation" => "Пересчёт по передаче",
            "Use latest experiment" => "Использовать последний эксперимент",
            "Observation file" => "Файл наблюдений",
            "Replication number" => "Номер репликации",
            "Physical node ID" => "ID физического станка",
            "DES node ID" => "ID узла DES",
            "DES operation ID" => "ID операции DES",
            "Sample a duration at each start" => "Выбирать замер при каждом старте",
            "Recalculate open scenario" => "Пересчитать открытый сценарий",
            "Experiment cancelled" => "Эксперимент отменён",
            "Scenario is valid" => "Сценарий прошёл проверку",
            "Run completed" => "Прогон завершён",
            "Files ready to save" => "Результаты готовы к сохранению",
            "released" => "Задание поступило",
            "delivered_to_inventory" => "Компонент поступил",
            "component_consumed" => "Компонент списан",
            "material_accepted" => "Принято узлом",
            "operation_started" => "Обработка началась",
            "operation_completed" => "Обработка завершена",
            "ready_for_transfer" => "Готово к передаче",
            "unblocked" => "Узел освобождён",
            "buffer_accepted" => "Принято буфером",
            "good_output" => "Годный выпуск",
            "scrap" => "Брак",
            "I/O" => "ПЛК",
            "Save" => "Сохранить",
            "Save scenario as" => "Сохранить сценарий как",
            "Open" => "Открыть",
            "Examples" => "Примеры",
            "Production cell" => "Производственная ячейка",
            "Parcel sorting" => "Сортировка посылок",
            "Flow alignment" => "Выравнивание потока изделий",
            "Tank temperature control" => "Регулирование температуры бака",
            "Filtration, heat exchange and filling" => "Фильтрация, теплообмен и розлив",
            "New" => "Новый",
            "Menu" => "Меню",
            "Save…" => "Сохранить…",
            "Save current project" => "Сохранение текущего проекта",
            "Save and open" => "Сохранить и открыть",
            "Open without saving" => "Открыть без сохранения",
            "Cancel" => "Отмена",
            "Save changes before opening the other project?" => {
                "Сохранить изменения перед открытием другого проекта?"
            }
            "Scene" => "Сцена",
            "3D scene" => "3D-сцена",
            "Process diagram" => "Схема процесса",
            "Automation scheme" => "Схема автоматизации",
            "ISO 10628 · Block diagram" => "ISO 10628 · Блок-схема",
            "ISO 10628 · Process flow (PFD)" => "ISO 10628 · Технологические потоки (PFD)",
            "ISO 10628 · Piping and instrumentation (P&ID)" => {
                "ISO 10628 · Трубопроводы и КИП (P&ID)"
            }
            "Main variant" => "Основной вариант",
            "New variant…" => "Новый вариант…",
            "Variant name" => "Название варианта",
            "Variant" => "Вариант",
            "Create variant" => "Создать вариант",
            "Manage variant…" => "Управление вариантом…",
            "Rename variant" => "Переименовать вариант",
            "Delete variant…" => "Удалить вариант…",
            "Confirm variant deletion" => "Подтвердить удаление варианта",
            "Synchronize control links" => "Синхронизировать связи управления",
            "Choose source variant" => "Выберите вариант-источник",
            "Control links already match." => "Связи управления совпадают.",
            "Add link" => "Добавить связь",
            "Remove link" => "Удалить связь",
            "Replace link" => "Заменить связь",
            "Apply selected links" => "Применить выбранные связи",
            "Add water equipment to see a process diagram." => {
                "Добавьте оборудование водяного контура, чтобы построить схему."
            }
            "Fit diagram" => "Вписать схему",
            "Drag symbols or the background. Select a pipe to move its bend." => {
                "Перетаскивайте символы и фон. Выберите трубу, чтобы переместить её изгиб."
            }
            "Diagram properties" => "Свойства на схеме",
            "Water connections" => "Соединения труб",
            "Pipe changes apply to the simulation project." => {
                "Эти соединения относятся к общему проекту симуляции."
            }
            "Reset pipe bend" => "Сбросить изгиб трубы",
            "Line data" => "Данные линии",
            "Equipment reference" => "Позиция оборудования",
            "Line reference" => "Поз. обозначение линии",
            "Medium" => "Среда",
            "Piping class" => "Класс трубопровода",
            "Pipe material" => "Материал трубы",
            "Nominal size (DN)" => "Номинальный размер (DN)",
            "Design flow (L/s)" => "Проектный расход (л/с)",
            "Design temperature (°C)" => "Проектная температура (°C)",
            "Secondary line" => "Второстепенная линия",
            "Diagram label" => "Подпись на схеме",
            "Auto-position symbol" => "Авторазмещение",
            "Instrumentation (GOST 21.208)" => "КИП (ГОСТ 21.208)",
            "Instrumentation (ISA-5.1)" => "КИП (ISA-5.1)",
            "Add symbol" => "Добавить обозначение",
            "Remove symbol" => "Удалить обозначение",
            "Indication" => "Показание",
            "Transmission" => "Передача сигнала",
            "Control" => "Регулирование",
            "Indicating control" => "Индикация и регулирование",
            "Alarm" => "Сигнализация",
            "Position number" => "Позиционный номер",
            "Loop number" => "Номер контура",
            "Field instrument" => "Полевой прибор",
            "Operator-accessible instrument" => "Прибор, доступный оператору",
            "Control output" => "Команда управления",
            "No output signal" => "Без выходного сигнала",
            "The signal documents an external control link." => {
                "Линия обозначает внешнюю связь управления."
            }
            "+ Add" => "+ Добавить",
            "Equipment" => "Оборудование",
            "Stations and staff" => "Станции и персонал",
            "Products" => "Изделия",
            "Import 3D model…" => "Импорт 3D-модели…",
            "Remove object" => "Удалить объект",
            "Inspector" => "Свойства",
            "Pause to edit properties" => "Поставьте симуляцию на паузу, чтобы изменить свойства.",
            "All tags" => "Все теги",
            "Tags" => "Теги",
            "Commands" => "Команды",
            "On" => "Вкл",
            "Off" => "Выкл",
            "No tags for this object" => "У этого объекта нет тегов.",
            "Run or step to apply scene changes and read live tags." => {
                "Нажмите «Пуск» или «Шаг», чтобы применить изменения сцены и открыть текущие теги."
            }
            "Tag command failed" => "Команда не выполнена",
            "Select a scene object to edit its properties and watch its tags." => {
                "Выберите объект на сцене, чтобы изменить его свойства и посмотреть теги."
            }
            "Position (m)" => "Положение (м)",
            "Yaw (°)" => "Поворот (°)",
            "Product" => "Изделие",
            "Manual box" => "Ящик своих размеров",
            "Length / height / width" => "Длина / высота / ширина",
            "Max speed (m/s)" => "Макс. скорость (м/с)",
            "Stroke (m)" => "Ход (м)",
            "Speed (m/s)" => "Скорость (м/с)",
            "Range (m)" => "Дальность (м)",
            "Interval (s)" => "Интервал (с)",
            "Mass (kg)" => "Масса (кг)",
            "20 kg" => "20 кг",
            "100 kg" => "100 кг",
            "Stale" => "Устарел",
            "Running" => "Работает",
            "Paused" => "На паузе",
            "Apply changes" => "Применить изменения",
            "New project" => "Новый проект",
            "There are unsaved changes in the current project." => {
                "В текущем проекте есть несохранённые изменения."
            }
            "Create empty project" => "Создать пустой проект",
            "Untitled line" => "Линия без названия",
            "Save project" => "Сохранение проекта",
            "Open project" => "Открытие проекта",
            "Project file path" => "Путь к файлу проекта",
            "Import 3D product" => "Импорт 3D-изделия",
            "Initial simulated date, seed and work calendars" => {
                "Начальная дата симуляции, зерно генератора и рабочие календари"
            }
            "Add weekday calendar" => "Добавить календарь по будням",
            "Catalog BOM: product → component → quantity" => {
                "Нормативный BOM: изделие → компонент → количество"
            }
            "Material ports and links" => "Материальные порты и связи",
            "Legacy assembly recipes" => "Рецепты сборки из сцены",
            "Conflicting recipes" => "Рецепты различаются",
            "Add compatible BOM suggestions" => "Добавить согласованный состав",
            "Apply production settings" => "Применить настройки производства",
            "Graphics quality" => "Качество графики",
            "Performance" => "Производительность",
            "Balanced" => "Баланс",
            "High quality" => "Высокое качество",
            "Language and graphics" => "Язык и графика",
            "Active" => "Текущий режим",
            "Backend saved. Restart Factory Sim to apply." => {
                "Графический режим сохранён. Перезапустите Factory Sim, чтобы применить его."
            }
            "Applied on next launch." => "Будет применено при следующем запуске.",
            "Reset view" => "Сбросить вид",
            "PLC connections" => "Подключения ПЛК",
            "Driver profiles and symbol mappings" => "Профили драйверов и привязки тегов",
            "Apply profiles" => "Применить профили",
            "Millimeters" => "Миллиметры",
            "Centimeters" => "Сантиметры",
            "Meters" => "Метры",
            "Inches" => "Дюймы",
            "The model importer stopped unexpectedly" => "Импорт модели неожиданно прервался",
            "STEP (.step, .stp), OBJ or STL" => "STEP (.step, .stp), OBJ или STL",
            "Model file path" => "Путь к файлу модели",
            "File units" => "Единицы файла",
            "Up axis" => "Ось вверх",
            "Import and place" => "Импортировать и разместить",
            "Pause the simulation to add the product." => {
                "Поставьте симуляцию на паузу, чтобы добавить изделие."
            }
            "Select product" => "Выберите изделие",
            "Emission" => "Режим подачи",
            "Single product" => "Одно изделие",
            "Exact series" => "Точная серия",
            "Probabilities" => "Вероятности",
            "Skip before drawing" => "Пропуск до выбора изделия",
            "Outcome" => "Исход",
            "Skip" => "Пропуск",
            "Count " => "Количество ",
            "Remove" => "Удалить",
            "Add outcome" => "Добавить исход",
            "Unassigned probability skips an emission." => {
                "Остаток вероятности до 100 % означает пропуск."
            }
            "Remove outcome" => "Удалить исход",
            "Formula" => "Формула",
            "t: seconds, hour: 0–24, weekday: 1–7. Result: 0–1." => {
                "t — секунды, hour — час суток (0–24), weekday — день недели (1–7). Результат от 0 до 1."
            }
            "s" => "с",
            "min" => "мин",
            "h" => "ч",
            "Hz" => "Гц",
            "sim Hz" => "Гц сим.",
            "Parcels" => "Изделий",
            "Area" => "Участок",
            "Input" => "Входное изделие",
            "Good output" => "Годное изделие",
            "Scrap model" => "Модель брака",
            "Same as good output" => "Как у годного изделия",
            "Cycle" => "Цикл",
            "Repair" => "Ремонт",
            "Scrap" => "Брак",
            "Failure per cycle" => "Отказ за цикл",
            "None" => "Нет",
            "Ports in local coordinates (m)" => "Порты в локальных координатах (м)",
            "Intake" => "Приём",
            "Unload with" => "Выгрузка",
            "Built-in gripper" => "Встроенный захват",
            "Set both output points on the conveyor surfaces within the robot's reach." => {
                "Укажите точки обоих выходов на поверхности конвейеров в пределах хода робота."
            }
            "This robot unloads machines automatically." => {
                "Робот автоматически разгружает станки."
            }
            "Unload route unavailable" => "Нет доступной траектории выгрузки",
            "waiting_unload" => "Ожидание выгрузки роботом",
            "Good outlet" => "Выход годных деталей",
            "Reject output" => "Выход брака",
            "Calendar" => "Календарь",
            "Off duty" => "Вне смены",
            "Create a calendar in Production." => "Создайте календарь в разделе «Производство».",
            "Repeat program" => "Повторять программу",
            "Program" => "Программа",
            "Move" => "Переместить",
            "Rotate" => "Повернуть",
            "Wait" => "Выдержка",
            "Wait signal" => "Ждать сигнал",
            "Grab" => "Захватить",
            "Release" => "Отпустить",
            "Angle (°)" => "Угол (°)",
            "Add step" => "Добавить шаг",
            "Left drag: move    Ctrl: bypass snap    Right drag: orbit    Shift + right drag: pan    Scroll: zoom" => {
                "ЛКМ: переместить · Ctrl: без привязки · ПКМ: вращение · Shift+ПКМ: сдвиг · Колесо: масштаб"
            }
            "Right drag: orbit    Shift + right drag: pan    Scroll: zoom" => {
                "ПКМ: вращение    Shift + ПКМ: сдвиг    Колесо: масштаб"
            }

            "Conveyor" => "Ленточный конвейер",
            "Pusher" => "Толкатель",
            "Photoelectric sensor" => "Фотоэлектрический датчик",
            "Emitter" => "Источник изделий",
            "Remover" => "Удалитель изделий",
            "Crate" => "Ящик",
            "Guard" => "Ограничитель",
            "Machining center" => "Обрабатывающий центр",
            "Manual assembly table" => "Ручной сборочный стол",
            "Automatic assembly table" => "Автоматический сборочный стол",
            "Requires an on-duty operator in this area" => {
                "Требуется оператор на смене в этой зоне"
            }
            "Runs without an operator" => "Работает без оператора",
            "Bill of materials" => "Спецификация состава (BOM)",
            "Component" => "Комплектующая",
            "Quantity" => "Количество",
            "Add component" => "Добавить комплектующую",
            "Two-axis Pick & Place" => "Двухосевой манипулятор",
            "XYZ Pick & Place" => "Манипулятор XYZ",
            "Technician" => "Наладчик",
            "Operator" => "Оператор",
            "Heated tank" => "Бак с подогревом",
            "Water circuit" => "Водяной контур",
            "Water source" => "Источник воды",
            "Water pump" => "Водяной насос",
            "Control valve" => "Регулируемый клапан",
            "Valve opening (%)" => "Открытие клапана (%)",
            "Water drain" => "Слив",
            "Water splitter" => "Тройник-разветвитель",
            "Water mixer" => "Тройник-смеситель",
            "Water flow meter" => "Расходомер",
            "Water thermometer" => "Термометр",
            "Water pressure gauge" => "Манометр",
            "Water filter" => "Фильтр воды",
            "Inline water heater" => "Проточный нагреватель",
            "Water heat exchanger" => "Теплообменник",
            "Liquid filler" => "Дозатор жидкости",
            "Bottle 0.5 L" => "Бутылка 0,5 л",
            "Canister 2 L" => "Канистра 2 л",
            "Water dirt (mg/L)" => "Загрязнение воды (мг/л)",
            "Stream temperature (°C)" => "Температура потока (°C)",
            "Pump dirt limit (mg)" => "Загрязнение до отказа (мг)",
            "Reset pump fault" => "Сброс отказа насоса",
            "Pump failed" => "Отказ насоса",
            "Pump wear (%)" => "Износ насоса (%)",
            "Pump failures" => "Число отказов насоса",
            "Clean filter resistance" => "Сопротивление чистого фильтра",
            "Loaded filter resistance" => "Сопротивление загрязнённого фильтра",
            "Replace filter cartridge" => "Заменить картридж",
            "Filter capacity (mg)" => "Ёмкость фильтра (мг)",
            "Filter loading (%)" => "Заполнение фильтра (%)",
            "Filter efficiency (%)" => "Эффективность фильтра (%)",
            "Pressure drop (kPa)" => "Перепад давления (кПа)",
            "Inlet dirt (mg/L)" => "Загрязнение на входе (мг/л)",
            "Water pressure (kPa)" => "Давление воды (кПа)",
            "Thermal conductance (W/K)" => "Теплопроводность аппарата (Вт/К)",
            "Circuit resistance" => "Сопротивление контура",
            "Heat to second circuit (W)" => "Тепло во второй контур (Вт)",
            "Second outlet temperature (°C)" => "Температура второго выхода (°C)",
            "Second outlet dirt (mg/L)" => "Загрязнение второго выхода (мг/л)",
            "First outlet flow (L/s)" => "Расход первого выхода (л/с)",
            "Second outlet flow (L/s)" => "Расход второго выхода (л/с)",
            "Fill container" => "Начать розлив",
            "Target dose (L)" => "Заданная доза (л)",
            "Container present" => "Тара на месте",
            "Liquid in container (L)" => "Объём в таре (л)",
            "Dose complete" => "Доза набрана",
            "Water inlet" => "Вход воды",
            "Water outlet" => "Выход воды",
            "Connect pipe…" => "Подключить трубу…",
            "Disconnect pipe" => "Отсоединить трубу",
            "No compatible free port" => "Нет совместимого свободного порта",
            "Maximum flow (L/s)" => "Макс. расход (л/с)",
            "Pump flow at zero head (L/s)" => "Задание насоса при нулевом напоре (л/с)",
            "Rated flow at zero head (L/s)" => "Номинальный расход при нулевом напоре (л/с)",
            "Shutoff head (m)" => "Напор при нулевом расходе (м)",
            "Fully open valve resistance" => "Сопротивление открытого клапана",
            "Pipe resistance per metre" => "Сопротивление трубы на метр",
            "Actual flow (L/s)" => "Фактический расход (л/с)",
            "Inlet flow (L/s)" => "Приток (л/с)",
            "Outlet flow (L/s)" => "Отток (л/с)",
            "Water level (%)" => "Уровень воды (%)",
            "Initial water volume (L)" => "Начальный объём воды (л)",
            "Mixer on" => "Включение мешалки",
            "Heater command (%)" => "Задание нагрева (%)",
            "Water feed (L/s)" => "Подача воды (л/с)",
            "Water temperature (°C)" => "Температура воды (°C)",
            "Heater output (W)" => "Мощность нагрева (Вт)",
            "Heater blocked" => "Нагрев заблокирован",
            "Initial water temperature (°C)" => "Начальная температура воды (°C)",
            "Ambient temperature (°C)" => "Температура среды (°C)",
            "Feed temperature (°C)" => "Температура подачи (°C)",
            "Working volume (L)" => "Рабочий объём (л)",
            "Heat loss (W/K)" => "Теплопотери (Вт/К)",
            "Maximum heater power (W)" => "Макс. мощность нагрева (Вт)",
            "Maximum feed (L/s)" => "Макс. подача (л/с)",
            "Passive flow guide" => "Пассивный выравниватель потока",
            "Inlet width (m)" => "Ширина входа (м)",
            "Outlet width (m)" => "Ширина выхода (м)",
            "Random spawn on conveyor" => "Случайная подача на конвейер",
            "Conveyor outside the feed area" => "Конвейер вне зоны подачи",
            "Choose a product without a production recipe for the emitter." => {
                "Для источника выберите изделие без производственного рецепта в этом проекте."
            }
            "Place the emitter above its conveyor to resume feeding." => {
                "Разместите источник над конвейером, чтобы возобновить подачу."
            }
            "Fixed position" => "Фиксированное положение",
            "Spawn blocked" => "Подача заблокирована",
            "Length (m)" => "Длина (м)",
            "Height (m)" => "Высота (м)",
            "Free roller" => "Свободный ролик",
            "Gravity chute" => "Гравитационный лоток",
            "Element library" => "Библиотека элементов",
            "Search elements" => "Поиск элементов",
            "All elements" => "Все",
            "Transport" => "Транспорт",
            "Sensors" => "Датчики",
            "Infeed and outfeed" => "Подача и отвод",
            "Guards" => "Ограждения",
            "No matching elements" => "Элементы не найдены",
            "Click to add or drag to the scene" => {
                "Нажмите, чтобы добавить, или перетащите на сцену"
            }
            "Belt conveyor 1 m" => "Ленточный конвейер 1 м",
            "Belt conveyor 4 m" => "Ленточный конвейер 4 м",
            "Belt conveyor 6 m" => "Ленточный конвейер 6 м",
            "Narrow belt conveyor" => "Узкий ленточный конвейер",
            "Roller conveyor 4 m" => "Рольганг 4 м",
            "Roller conveyor 6 m" => "Рольганг 6 м",
            "Conveyor scale 100 kg" => "Конвейерные весы 100 кг",
            "Straight guide" => "Прямые направляющие",
            "Long fence panel" => "Длинная секция ограды",
            "Wide stop blade" => "Широкий отсекатель",
            "Roller conveyor" => "Роликовый конвейер",
            "Stop blade" => "Выдвижной стопор",
            "Conveyor scale" => "Конвейерные весы",
            "Capacitive sensor" => "Ёмкостный датчик",
            "Light array" => "Световая завеса",
            "Stack light" => "Сигнальная колонна",
            "Fence panel" => "Секция ограждения",
            "Safety door" => "Защитная дверь",
            "Turntable" => "Поворотный стол",
            "Chain transfer" => "Цепной перегружатель",
            "Standard carton" => "Стандартная картонная коробка",
            "Tall carton" => "Высокая картонная коробка",
            "Low plastic box" => "Низкий пластиковый ящик",
            "Raw material" => "Заготовка",
            "Product base" => "Основание изделия",
            "Product lid" => "Крышка изделия",
            "Assembled product" => "Собранное изделие",

            "Simulation running" => "Симуляция запущена",
            "Elapsed simulation time" => "Модельное время",
            "Enable" => "Разрешить работу",
            "Target speed" => "Заданная скорость",
            "Belt speed" => "Скорость ленты",
            "Extend" => "Выдвинуть",
            "Front limit" | "front" => "Передний датчик",
            "Back limit" | "back" => "Задний датчик",
            "Stroke" => "Ход",
            "Detected" | "detected" => "Обнаружено",
            "Distance" => "Расстояние",
            "Emitted" => "Подано",
            "Skipped" => "Пропущено",
            "Invalid probability" => "Ошибка вероятности",
            "Removed" => "Удалено",
            "forward" => "Вперёд",
            "reverse" => "Назад",
            "raise" => "Поднять",
            "raised" => "Поднят",
            "aligned" => "Согласована",
            "red" => "Красный",
            "yellow" => "Жёлтый",
            "green" => "Зелёный",
            "open" => "Открыть",
            "closed" => "Закрыта",
            "obstructed" => "Препятствие",
            "turn" => "Повернуть",
            "limit_0" => "Предел 0°",
            "limit_90" => "Предел 90°",
            "left" => "Влево",
            "right" => "Вправо",
            "Analog speed (V)" => "Аналоговая скорость (В)",
            "Weight (kg)" => "Масса (кг)",
            "Weight (V)" => "Сигнал весов (В)",
            "Distance (m)" => "Расстояние (м)",
            "Distance (V)" => "Сигнал расстояния (В)",
            "beam_1" => "Луч 1",
            "beam_2" => "Луч 2",
            "beam_3" => "Луч 3",
            "beam_4" => "Луч 4",
            "beam_5" => "Луч 5",
            "beam_6" => "Луч 6",
            "beam_7" => "Луч 7",
            "beam_8" => "Луч 8",
            "Blocked beams" => "Маска перекрытых лучей",
            "Blocked beams (V)" => "Сигнал завесы (В)",
            "Table angle (°)" => "Угол стола (°)",
            "Lift (m)" => "Подъём (м)",
            "Door angle (°)" => "Угол двери (°)",
            "start" => "Пуск",
            "stop" => "Стоп",
            "reset" => "Сброс",
            "emergency" => "Аварийный останов",
            "busy" | "Busy" => "Занят",
            "fault" => "Отказ",
            "input_error" => "Неподходящее изделие",
            "repairing" => "Ремонтируется",
            "waiting_operator" => "Ожидание оператора",
            "blocked" => "Выход занят",
            "interlock" => "Блокировка дверью",
            "good_count" => "Годных изделий",
            "scrap_count" => "Бракованных изделий",
            "failure_count" => "Отказов",
            "Machining progress (%)" => "Ход обработки (%)",
            "Assembly progress (%)" => "Ход сборки (%)",
            "Waiting for components" => "Ожидание комплектующих",
            "Components collected" => "Комплектующих собрано",
            "Components required" => "Комплектующих требуется",
            "Repair progress (%)" => "Ход ремонта (%)",
            "signal" => "Сигнал",
            "moving" => "Движется",
            "holding" => "Удерживает изделие",
            "waiting" => "Ожидает",
            "done" => "Программа завершена",
            "Program step" => "Шаг программы",
            "x" => "Ось X",
            "y" => "Ось Y",
            "z" => "Ось Z",
            "angle" => "Угол захвата",
            "On duty" => "На смене",
            "starting" => "Подключение",
            "connected" => "Подключено",
            "disabled" => "Отключено",
            "disabled for this run" => "Отключено для этого запуска",
            "disconnected" => "Связь потеряна",
            "listening · no controller" => "Ожидание подключения контроллера",

            "Error" => "Ошибка",
            "invalid scale" => "Некорректный масштаб",
            "model file exceeds 32 MiB" => "Файл модели превышает 32 МиБ",
            "STEP must be a text file" => "Файл STEP должен быть текстовым",
            "CAD kernel could not tessellate this STEP file" => {
                "Ядро CAD не смогло построить сетку из файла STEP"
            }
            "read STL mesh" => "Ошибка чтения сетки STL",
            "read OBJ mesh" => "Ошибка чтения сетки OBJ",
            "model exceeds the triangle limit" => "В модели слишком много треугольников",
            "choose a STEP, OBJ or STL model" => "Выберите модель в формате STEP, OBJ или STL",
            "model must enclose a three-dimensional volume for physics" => {
                "Для симуляции модель должна иметь объём"
            }
            "invalid triangle index" => "Некорректный индекс треугольника",
            "non-finite model coordinate" => "Некорректная координата вершины",
            "expected a standalone STEP part with one data section" => {
                "Требуется отдельная деталь STEP с одной секцией данных"
            }
            "expected a STEP part with a single shell" => "Требуется деталь STEP с одной оболочкой",
            "one or more STEP faces could not be converted" => {
                "Не удалось преобразовать некоторые грани STEP"
            }
            "one or more STEP faces could not be tessellated" => {
                "Не удалось построить сетку для некоторых граней STEP"
            }
            "invalid duration" => "Некорректная длительность",
            "weekdays must be 1–7" => "Дни недели задаются числами от 1 до 7",
            "invalid shift time" => "Некорректное время смены",
            "invalid formula characters or length" => "Недопустимые символы или длина формулы",
            "unknown formula variable" => "Неизвестная переменная в формуле",
            "series must contain an outcome" => "В серии должен быть хотя бы один исход",
            "probability must be in [0, 1]" | "probability outside [0, 1]" => {
                "Вероятность должна быть от 0 до 1"
            }
            "sum of static probabilities exceeds 1" => {
                "Сумма постоянных вероятностей превышает 100 %"
            }
            "project name cannot be empty" => "У проекта должно быть название",
            "empty calendar id" => "У календаря должен быть идентификатор",
            "invalid robot speed" => "Некорректная скорость робота",
            "program must have 1–256 steps" => "В программе должно быть от 1 до 256 шагов",
            "point outside robot reach" => "Точка вне рабочей зоны робота",
            "invalid gripper angle" => "Некорректный угол захвата",
            "too many emitter outcomes" => "Слишком много исходов подачи",
            "sum of probabilities exceeds 1" => "Сумма вероятностей превышает 100 %",
            "no settings directory" => "Не удалось определить папку настроек",
            "invalid settings path" => "Некорректный путь к настройкам",
            _ => label,
        }
    }

    pub fn weekday(self, day: Weekday) -> &'static str {
        let names = match self {
            Self::English => ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"],
            Self::Russian => ["Пн", "Вт", "Ср", "Чт", "Пт", "Сб", "Вс"],
        };
        names[day.num_days_from_monday() as usize]
    }

    pub fn error(self, details: &str) -> String {
        if self == Self::English {
            return details.to_owned();
        }
        let translated = details
            .split(": ")
            .map(|item| self.text(item))
            .collect::<Vec<_>>()
            .join(": ");
        if translated == details {
            format!("{} — {details}", self.text("Error"))
        } else {
            translated
        }
    }
}
