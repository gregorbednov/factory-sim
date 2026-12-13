#[cfg(feature = "studio")]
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
            "Unsuccessful replications" => "Неуспешные прогоны",
            "Review measurements including unsuccessful runs in DES" => "Открыть замеры в DES, включая неуспешные прогоны",
            "Review measurements in DES" => "Открыть замеры в DES",
            "Tick" => "Такт",
            "Configured fault conflicts with the new range" => "Настроенный отказ несовместим с новым диапазоном",
            "Replay fault conflicts with the new range" => "Отказ в записи повтора несовместим с новым диапазоном",
            "Controllers disabled after binding removal" => "Контроллеры отключены после удаления привязок",
            "Disabled controllers" => "Отключённые контроллеры",
            "Replication" => "Репликация",
            "Completed" => "Завершено",
            "Task success" => "Доля успешных заданий",
            "Mean wait, ticks" => "Среднее ожидание, такты",
            "Good output per hour" => "Годных изделий в час",
            "Replications" => "Репликации",
            "Embedded controllers" => "Встроенные контроллеры",
            "Add embedded controller" => "Добавить встроенный ПЛК",
            "Remove controller" => "Удалить контроллер",
            "Period, ticks" => "Период, такты",
            "Backend" => "Бэкенд",
            "Load program" => "Загрузить программу",
            "Remove binding" => "Удалить привязку",
            "Add binding" => "Добавить привязку",
            "Commissioning series" => "Серия виртуальной наладки",
            "Worker threads" => "Рабочие потоки",
            "Initial seed" => "Начальный seed",
            "Scenario JSON" => "Сценарий JSON",
            "Compare controllers from project" => "Сравнить с ПЛК из проекта",
            "Open replay stand" => "Открыть повтор на стенде",
            "Export replay project" => "Сохранить стенд для повтора",

            "Prioritize deadlines" => "Приоритет по срокам",
            "Release order" => "В порядке выпуска",
            "Target load share" => "Целевая доля назначений",
            "Joint reserve and scheduling" => "Совместный подбор резерва и расписания",
            "Search budget (policies)" => "Бюджет поиска, вариантов",
            "Find schedule" => "Подобрать расписание",
            "Use one order directly, or add rows for a portfolio." => {
                "Для одного заказа достаточно выбрать выход, количество и срок. Для портфеля добавьте строки заказов."
            }
            "Conflicting equipment definitions" => "Различается содержимое пакетов одной версии",
            "Add order" => "Добавить заказ",
            "DES verification series" => "Контрольная серия DES",
            "Route output" => "Выход техкарты",
            "Extra kits" => "Резерв комплектов",
            "Portfolio" => "Портфель заказов",
            "Proven minimum" => "Доказанный минимум",
            "Exact probability" => "Точная вероятность",
            "Reserve lower bound" => "Нижняя граница резерва",
            "Gap" => "Разрыв",
            "Kits" => "компл.",
            "Accepted on time" => "Принято в срок в среднем",
            "All orders on time" => "Весь портфель в срок",
            "Applied portfolio schedule" => "Применено расписание портфеля заказов",
            "Remove portfolio schedule" => "Снять расписание",
            "Find minimum reserve" => "Подобрать минимальный резерв",
            "Blanks" => "заготовок",
            "Find reserve" => "Подобрать резерв",
            "Blanks to prepare" => "Подготовить заготовок",
            "Extra blanks" => "Резерв",
            "Increase the batch one cycle at a time until reliability is independently confirmed." => {
                "Размер партии увеличивается по одному циклу до независимого подтверждения надёжности."
            }
            "Smallest batch confirmed among the tested variants. The lower bound accounts for repeated checks." => {
                "Наименьшая партия, подтвердившая порог среди проверенных вариантов. Нижняя граница учитывает повторные проверки."
            }
            "Lowest scrap probability" => "По наименьшей вероятности брака",
            "Completed trials" => "Выполнено прогонов",
            "Fast and precise machines" => "Быстрый и точный станки",
            "Compare two strategies for 8 good parts in 1100 ms" => {
                "Две стратегии выпуска 8 годных деталей за 1100 мс"
            }
            "Verification settings applied" => {
                "Параметры проверочной серии перенесены в обычный расчёт"
            }
            "Check route output and cycle limit." => "Проверьте выход техкарты и лимит циклов.",
            "Deadline" => "Срок",
            "No training variant reached the required bound. The most reliable variant was checked." => {
                "При подборе ни один вариант не достиг требуемой нижней границы. Проверен вариант с наибольшей вероятностью."
            }
            "Mean final source stock" => "Остаток у источника в среднем",
            "Machine totals include all routes. Utilization is measured over the whole deadline." => {
                "Загрузка учитывает все техкарты за весь заданный срок."
            }
            "Time without processing" => "Без обработки",
            "Shortest queue" => "По длине очереди",
            "Earliest finish" => "По времени завершения",
            "Time per good unit" => "По времени на годное изделие",
            "Settings on this machine" => "Параметры на этом оборудовании",
            "Override operation time" => "Своя длительность операции",
            "Override scrap probability" => "Своя вероятность брака",
            "Unchecked fields use the operation catalog." => {
                "Остальные значения берутся из каталога."
            }
            "Optimize production plan" => "Оптимизация производственного плана",
            "Reset optimized settings" => "Сбросить параметры оптимизации",
            "Advance batch" => "Партия с резервом",
            "Replace losses" => "Восполнение потерь",
            "Cycle limit" => "Лимит циклов",
            "Deadline, ms" => "Срок выполнения, мс",
            "One cycle requests a full set of blanks for the route." => {
                "Один цикл запрашивает полный комплект заготовок по техкарте."
            }
            "Minimum blanks at required reliability" => "Минимум заготовок при заданной надёжности",
            "Maximum chance of meeting the plan" => "Максимальная вероятность выполнения плана",
            "Required probability, %" => "Требуемая вероятность, %",
            "Trials per candidate" => "Испытаний на вариант",
            "Independent verification trials" => "Испытаний для независимой проверки",
            "Test every batch size" => "Перебрать все размеры партии",
            "Up to this many trials:" => "Верхняя оценка числа прогонов",
            "Quick search refines the most promising batch sizes." => {
                "Быстрый поиск уточняет размер партии вокруг лучшего варианта."
            }
            "Compare production plans" => "Сравнить варианты",
            "Independent verification" => "Независимая проверка",
            "Lower 95% bound" => "Нижняя 95%-я граница",
            "Threshold" => "Порог",
            "Required reliability confirmed" => "Требуемая надёжность подтверждена",
            "Required reliability unconfirmed" => "Требуемая надёжность не подтверждена",
            "Mean blanks" => "Заготовок в среднем",
            "Cycles" => "Циклы",
            "P90 time to target in successful trials" => {
                "P90 времени достижения плана в успешных испытаниях"
            }
            "Material and machine use" => "Расход материалов и загрузка оборудования",
            "Utilization" => "Загрузка",
            "Completed operations" => "Завершено операций",
            "Mean starts" => "Запусков в среднем",
            "Compared variants" => "Сравнение вариантов",
            "Lower bound" => "Нижняя граница",
            "Apply to DES calculation" => "Применить к обычному расчёту",
            "Model changed since comparison" => "После сравнения модель изменилась",
            "Save comparison" => "Сохранить сравнение",
            "Experiment interrupted" => "Расчёт прерван",
            "Cancelled" => "Отменено",

            "Instructor mode" => "Режим преподавателя",
            "Hide when reopening this project" => "Скрывать при следующем открытии проекта",
            "Fault settings" => "Настройки отказов",
            "Show fault settings" => "Показать настройки отказов",
            "Scene tree" => "Дерево сцены",
            "Show everything now" => "Показать всё сейчас",
            "Configure signal fault" => "Настроить отказ сигнала",
            "Active signal fault" => "Активный отказ сигнала",
            "Always on" => "Всегда включён",
            "Always off" => "Всегда выключен",
            "Fixed value" => "Фиксированное значение",
            "Measurement or setpoint offset" => "Смещение показания или уставки",
            "Intermittent replacement" => "Периодическая подмена",
            "Replacement signal value" => "Значение подмены",
            "Offset in signal units" => "Смещение в единицах сигнала",
            "Period in ticks (120/s)" => "Период в тактах (120/с)",
            "Active ticks in each period" => "Тактов подмены за период",
            "Apply fault" => "Применить отказ",
            "Clear fault" => "Снять отказ",
            "Scenario start" => "Начало сценария",
            "Window start" => "Начало ТО",
            "Window end" => "Конец ТО",
            "Planned maintenance" => "Плановое обслуживание",
            "Remove interval" => "Удалить интервал",
            "Add interval" => "Добавить интервал",
            "Failures use operating time; work resumes after repair." => {
                "Наработка учитывает только время обработки. После ремонта операция продолжается."
            }
            "Failures requiring repair" => "Отказы, требующие ремонта",
            "Mean operating time to failure, ms" => "Средняя наработка на отказ, мс",
            "Repair duration, ms" => "Длительность ремонта, мс",
            "Monte Carlo trials" => "Испытания Монте-Карло",
            "All attempts completed" => "Все попытки завершены",
            "Good output target reached" => "Достигнут план годных",
            "Select route" => "Выберите техкарту",
            "The batch is set before the trial. Only good output counts toward the target." => {
                "Размер партии задаётся до испытания. План считается по годным изделиям."
            }
            "Replace lost output in whole cycles within the time limit. Count units already in process toward the target." => {
                "Потери восполняются целыми циклами до конца заданного времени. Изделия в работе входят в расчёт потребности."
            }
            "Consumer order schedules" => "По заказам потребителей",
            "Blank supply" => "Снабжение заготовками",
            "Unlimited stock" => "Неограниченный запас",
            "Periodic lots" => "Поставки партиями",
            "Blanks per delivery" => "Заготовок в поставке, шт.",
            "Supply period, ms" => "Период поставок, мс",
            "Delivery delays" => "Задержки поставок",
            "Chance of delay, %" => "Вероятность задержки, %",
            "Mean delay when late, ms" => "Средняя задержка при опоздании, мс",
            "supply_arrived" => "Партия заготовок поступила",
            "supply_delayed" => "Поставка задержана",
            "Deliveries received" => "Поступило партий",
            "Delayed deliveries" => "Задержано поставок",
            "Blanks in stock" => "Заготовок в запасе",
            "Batch with advance reserve" => "Партия с резервом",
            "Produce until good output target" => "До заданного числа годных",
            "Production mode" => "Режим выпуска",
            "Reserve calculation" => "Расчёт резерва",
            "Percent of expected excess" => "От расчётного излишка",
            "Percent of target" => "От плана",
            "Planned batch including reserve" => "Размер партии с резервом",
            "Production quantity, pcs" => "План годных изделий, шт.",
            "Units launched" => "Запущено, шт.",
            "Lost output" => "Потери выпуска, шт.",
            "Mean good output on planned route" => {
                "Годные по плановой техкарте, среднее (мин–макс)"
            }
            "Planned route" => "Плановая техкарта",
            "DES experiment duration, ms" => "Длительность DES-эксперимента, мс",
            "Trials" => "Испытаний",
            "Set DES duration" => {
                "Введите длительность в миллисекундах, чтобы ограничить время прогона"
            }
            "DES experiment" => "Параметры DES-эксперимента",
            "Until completion" => "До завершения",
            "Start new DES run" => "Запустить новый расчёт",
            "Queued" => "В очереди",
            "Good output target" => "План годных изделий, шт.",
            "Mean good output" => "Годные, среднее (мин–макс)",
            "Mean scrap" => "Брак, среднее",
            "Mean failures" => "Отказы, среднее",
            "Mean trial duration" => "Средняя длительность",
            "Target reached" => "Выполнен план",
            "First trial and event journal" => "Первое испытание и журнал событий",
            "Failures" => "Отказы",
            "Update available" => "Доступно обновление",
            "Installed version" => "Установлена версия",
            "What’s new" => "Что нового",
            "Later" => "Позже",
            "Download update" => "Скачать обновление",
            "NixOS update instructions" => "Как обновить в NixOS",
            "Good" => "Годные",
            "Time" => "Время",
            "finished" => "Выпуск завершён",
            "Route settings" => "Параметры карты",
            "Add operation step" => "Добавить шаг операции",
            "Validated previous version" => "Проверена предыдущая версия модели",
            "Add" => "Добавить",
            "Testbed" => "Стенд",
            "Route map" => "Техкарта",
            "Testbed experiment" => "Эксперимент на стенде",
            "Show on equipment" => "Показать на оборудовании",
            "Return to transfer" => "Вернуться к передаче",
            "Search operations" => "Поиск операций",
            "Available paths" => "Доступно путей",
            "Clear selection" => "Снять выделение",
            "Model changed since this run" => "Модель изменилась после этого прогона",
            "Panels" => "Панели",
            "Properties and tags" => "Свойства и теги",
            "Edit" => "Правка",
            "Cut" => "Вырезать",
            "Copy" => "Копировать",
            "Paste" => "Вставить",
            "Planned" => "Запланировано",
            "Diagram tools" => "Схема",
            "Import" => "Импорт",
            "Language" => "Язык",
            "Close project" => "Закрыть проект",
            "Close without saving" => "Закрыть без сохранения",
            "Save changes before closing this project?" => {
                "Сохранить изменения перед закрытием этого проекта?"
            }
            "No open projects" => "Нет открытых проектов",
            "Playback speed range" => "Скорость симуляции от 0,01× до 16×",
            "Simulation" => "Симуляция",
            "Simulation speed" => "Скорость симуляции",
            "Grid" => "Сетка",
            "View" => "Вид",
            "Close" => "Закрыть",
            "No equipment on the diagram" => "На схеме нет оборудования",
            "Element categories" => "Категории элементов",
            "Discard changes" => "Отменить изменения",
            "Connection" => "Подключение",
            "Tag mappings" => "Привязки тегов",
            "Connection status" => "Состояние",
            "Add connection" => "Добавить подключение",
            "Remove connection" => "Удалить подключение",
            "Enabled" => "Включено",
            "No PLC profiles are applied" => "Нет применённых профилей ПЛК",
            "Add a PLC connection to configure its endpoint and tags." => {
                "Добавьте подключение ПЛК, чтобы настроить адрес и теги."
            }
            "Protocol" => "Протокол",
            "Modbus TCP client" => "Клиент Modbus TCP",
            "Modbus TCP server" => "Сервер Modbus TCP",
            "OPC UA client" => "Клиент OPC UA",
            "Endpoint URL" => "URL сервера",
            "IP address and port" => "IP-адрес и порт",
            "Unit ID" => "Адрес устройства",
            "Sign and encrypt" => "Подпись и шифрование",
            "PKI directory" => "Каталог сертификатов PKI",
            "Polling interval, ms" => "Интервал опроса, мс",
            "Reset outputs on disconnect" => "Сбрасывать выходы при потере связи",
            "Coil" => "Coil · дискретный выход",
            "Discrete input" => "Discrete input · дискретный вход",
            "Holding register" => "Holding register · регистр записи",
            "Input register" => "Input register · регистр входа",
            "Address" => "Адрес",
            "Scale" => "Масштаб",
            "Add mapping" => "Добавить привязку",
            "Node ID" => "Node ID",
            "Place equipment with tags before adding mappings." => {
                "Добавьте оборудование с тегами на сцену."
            }
            "Applying profiles restarts the simulation." => {
                "При применении профилей симуляция перезапускается."
            }
            "New operation" => "Новая операция",
            "The catalog includes operations already used on equipment." => {
                "В каталог входят операции, уже используемые на оборудовании."
            }
            "Machining operation" => "Обработка",
            "Assembly uses the bill of materials of the result." => {
                "Сборка использует состав изделия, выбранного как результат."
            }
            "The result can be selected as the input of the next operation." => {
                "Результат можно выбрать как заготовку для следующей операции."
            }
            "Result type" => "Тип результата",
            "Input material" => "Входная заготовка",
            "New material type…" => "Новый тип детали…",
            "Unspecified" => "Не задано",
            "New material name" => "Название нового типа",
            "Operation saved" => "Операция сохранена",
            "Unsaved project" => "Проект не сохранён",
            "Run" => "Пуск",
            "Pause" => "Пауза",
            "Step" => "Шаг",
            "Reset" => "Сброс",
            "Settings" => "Настройки",
            "Production" => "Производство",
            "Simulation testbed" => "Имитационный стенд",
            "Save project as" => "Сохранить проект как…",
            "Project saved" => "Проект сохранён",
            "Project opened" => "Проект открыт",
            "Replace the existing file" => "Заменить существующий файл",
            "File" => "Файл",
            "Samples" => "Примеры",
            "Undo" => "Отменить",
            "Redo" => "Повторить",
            "Machining, inspection and robot sorting" => "Обработка, контроль и сортировка роботом",
            "Material handoff between two machines" => "Передача детали между двумя станками",
            "Conveyors, sensors and parcel sorting" => "Конвейеры, датчики и сортировка посылок",
            "Align parts along a conveyor" => "Выравнивание изделий на конвейере",
            "Control water level and temperature" => "Управление уровнем и температурой воды",
            "Treat, heat and bottle water" => "Подготовка, нагрев и розлив воды",
            "Simulation controls" => "Симуляция",
            "Inspection" => "Проверка",
            "Setup" => "Настройка",
            "Modeling" => "Моделирование",
            "Calculation" => "Расчёт",
            "Measurements" => "Измерения",
            "From measurements" => "По измерениям",
            "Scenario default" => "По умолчанию в сценарии",
            "The cell is missing from the model" => "Ячейка отсутствует в модели",
            "No equipment can run this step" => "Для шага нет исполнителя",
            "Incompatible materials" => "Несовместимые материалы",
            "Technology system" => "Технологическая система",

            "Separate equipment and technological routes" => {
                "Разделить оборудование и технологические карты"
            }
            "Technological routes" => "Технологические карты",
            "Derived arrows" => "Дублирующие стрелки",
            "Derived arrow legend" => {
                "Голубые стрелки показывают допустимые пути. Красные показывают пути, исключённые вручную."
            }
            "Operation name" => "Название операции",
            "Cutting and machining" => "Раскрой и обработка",
            "Choose route" => "Выберите карту",
            "New route name" => "Название новой карты",
            "Create route" => "Создать карту",
            "Save route settings" => "Сохранить параметры карты",
            "Choose route node" => "Выберите операцию, источник или потребителя",
            "Add to route" => "Добавить на карту",
            "Product on new arrow" => "Изделие на новой стрелке",
            "Quantity on arrow" => "Количество на стрелке",
            "Add source output" => "Добавить выход источника",
            "Add port pair" => "Добавить пару портов",
            "Remove route node" => "Удалить узел карты",
            "Remove arrow" => "Удалить стрелку",
            "Save arrow" => "Сохранить стрелку",
            "Restore path" => "Восстановить путь",
            "Exclude path" => "Исключить путь",
            "Route accumulator norms" => "Нормы накопления для карты",
            "Unknown share guidance" => {
                "Если доля неизвестна, поток занимает 0%. Для таких потоков удобнее режим в штуках."
            }
            "After source" => "После источника",
            "Save storage norm" => "Сохранить норму",
            "Choose operation" => "Выберите операцию",
            "ms" => "мс",
            "Open operation properties" => "Открыть свойства операции",
            "No available operations" => "Нет доступных операций",
            "Assign operation to equipment" => "Добавить операцию на оборудование",

            "Draw the material flow" => "Редактировать схему потоков",
            "Legacy equipment assignments" => "Назначения по ячейкам",
            "Draw a flow from sources to consumers. DES uses the connected ports." => {
                "Постройте путь от источников до потребителей. DES рассчитает поток по соединённым портам."
            }
            "Create technology diagram" => "Создать технологическую схему",
            "Add from testbed" => "Добавить со стенда",
            "Testbed library type" => "Тип из библиотеки стенда",
            "No library type" => "Без шаблона",
            "Add missing to testbed" => "Добавить недостающее на стенд",
            "Save a testbed library type on a node first" => {
                "Сохраните тип из библиотеки в свойствах узла."
            }
            "Equipment added to the testbed" => "Добавлено объектов на стенд",
            "No missing equipment" => "Все выбранные объекты уже есть на стенде.",
            "On the testbed" => "На стенде",

            "Select an input port to connect. Select the output again to cancel." => {
                "Выберите вход для соединения. Повторный выбор выхода отменяет соединение."
            }
            "Drag an output to an input, or click them in order. Drag the card to move it." => {
                "Перетяните выход на вход или щёлкните их по очереди. Для перемещения потяните за карточку."
            }
            "Linked stand equipment is unavailable" => "Привязанный объект стенда недоступен",
            "Remove equipment link" => "Удалить связь",
            "Source releases" => "Выпусков из источника",
            "Release interval, ms" => "Интервал выпуска, мс",
            "Add operation" => "Добавить операцию",
            "Remove operation" => "Удалить операцию",
            "Technology source" => "Источник",
            "Nodes with material remaining" => "Узлы с остатками",
            "Product code" => "Код изделия",
            "Capacity limit" => "Предел вместимости",
            "Capacity mode" => "Режим вместимости",
            "Slots" => "В штуках",
            "Percentage" => "В процентах",
            "Limit slots" => "Ограничить число мест",
            " slots" => " шт.",
            "Scrap probability, %" => "Вероятность брака, %",
            "Per item" => "По отдельным изделиям",
            "Per batch" => "По всему раскрою",
            "Scrap mode guidance" => {
                "При малом объёме производства и экономии материала чаще учитывают брак отдельных изделий. При высокой серийности чаще оценивают брак всего раскроя за цикл."
            }

            "Space" => "По пространству",
            "Weight" => "По массе",
            "Capacity share per item" => "Доля ёмкости на одно изделие",
            "Port pair" => "Пара",
            "Port name" => "Имя порта",
            "Remove port" => "Удалить порт",
            "Add input" => "Добавить вход",
            "Add output" => "Добавить выход",
            "Save node" => "Сохранить узел",
            "Remove node" => "Удалить узел",
            "Input port" => "Вход",
            "Output port" => "Выход",
            "Accumulator" => "Накопитель",
            "Assembly table" => "Сборочный стол",
            "Consumer" => "Потребитель",

            "No executable operations" => "Сначала назначьте операцию оборудованию",
            "Assign executor" => "Назначить исполнителя",
            "Back to equipment" => "К оборудованию",
            "Save and assign" => "Сохранить и назначить",
            "Operation kind does not match this equipment" => {
                "Тип операции не подходит выбранному оборудованию"
            }
            "Back to route" => "Вернуться к маршруту",
            "Search equipment" => "Поиск оборудования",
            "Unassigned equipment" => "Без назначения",
            "DES only" => "Только DES",
            "Add equipment from the library to get started." => {
                "Добавьте оборудование из библиотеки."
            }
            "Select equipment to see its operations." => {
                "Выберите оборудование, чтобы увидеть его операции."
            }
            "Choose a cell for this equipment" => "Выберите ячейку для оборудования",
            "Assigned operations" => "Назначенные операции",
            "Remove assignment" => "Снять назначение",
            "Duration, ms" => "Длительность, мс",
            "Scrap probability" => "Вероятность брака",
            "New operation and assign" => "Создать и назначить операцию",
            "Own duration" => "Своя длительность, мс",
            "Own scrap probability" => "Своя вероятность брака",
            "Save assignment" => "Сохранить назначение",
            "No routes use this assignment" => "Это назначение пока не используется в маршрутах",
            "Affected route steps" => "Затронутые шаги маршрутов",
            "Equipment override" => "Для станка",
            "From catalog" => "Из каталога",
            "Machines" => "Станков",
            "Routes" => "Маршруты",
            "Operations" => "Операции",
            "Validate" => "Проверить",
            "Results" => "Результаты",
            "Experiment" => "Эксперимент",
            "Apply measurements" => "Применить замеры",
            "Library" => "Библиотека",
            "Import 3D" => "Импорт 3D…",
            "No tags available" => "В проекте пока нет тегов",
            "Diagram sheets" => "Листы",
            "Diagram variants" => "Варианты и обозначения",
            "Diagram view" => "Вид схемы",
            "Zoom out" => "Уменьшить масштаб",
            "Zoom in" => "Увеличить масштаб",
            "Selected node" => "Выбранный узел",
            "Workspace" => "Рабочее пространство",
            "Place equipment and run the scene" => "Расстановка оборудования и запуск сцены",
            "Routes, operations and DES runs" => "Маршруты, операции и прогоны DES",
            "Equipment connections and control loops" => "Связи оборудования и контуры управления",
            "Replace production draft?" => "Заменить черновик модели?",
            "Save the current draft to a new file before replacing it." => {
                "Перед заменой можно сохранить текущий черновик в новый файл."
            }
            "Save draft and continue" => "Сохранить и продолжить",
            "Replace draft" => "Заменить",
            "Model stored in project. Save the project to keep it." => {
                "Модель записана в проект. Сохраните проект, чтобы оставить её в файле."
            }
            "Name" => "Название",
            "Scenario" => "Сценарий",
            "Orders" => "Задания",
            "Fit route" => "Вписать маршрут",
            "Actual size" => "Масштаб 100%",
            "Add a product to build its route." => "Добавьте изделие, чтобы построить его маршрут.",
            "Assign for DES" => "Назначить для DES",
            "Operations available in DES" => "Операция доступна в DES",
            "Testbed recipe" => "Рецепт имитационного стенда",
            "No model recipe is active" => "Рецепт из модели производства ещё не активирован",
            "Operation is incompatible with this machine" => {
                "Тип операции не подходит выбранному оборудованию"
            }
            "Planning and technology" => "Планирование и технология",
            "New model" => "Новая модель",
            "Parallel assembly" => "Сборка из параллельных ветвей",
            "Open a valid JSON document to edit the route." => {
                "Чтобы редактировать маршрут, откройте корректный сценарий."
            }
            "Load model from scene" => "Открыть модель из проекта",
            "Store model in scene" => "Сохранить модель в проекте",
            "Product routes" => "Маршруты изделий",
            "Operation catalog" => "Каталог операций",
            "Equipment assignments" => "Оборудование",
            "Orders and stock" => "Задания и запасы",
            "Product ID" => "ID изделия",
            "Add product" => "Добавить изделие",
            "Produce shortages on demand" => "Изготавливать недостающие единицы",
            "Component list" => "Состав изделия",
            "Set component quantity" => "Задать количество",
            "Select a step to edit it. Drag it to a plus within its branch to reorder." => {
                "Выберите шаг для редактирования. Чтобы изменить порядок, перетащите шаг на «+» в его ветви."
            }
            "Drag an operation from the catalog onto a machine in this stage." => {
                "Перетащите операцию из каталога на станок в выбранной ячейке."
            }
            "Insert route step" => "Вставить шаг маршрута",
            "Edit route step" => "Редактировать шаг маршрута",
            "Save route step" => "Сохранить шаг",
            "Move step earlier" => "Переместить раньше",
            "Move step later" => "Переместить позже",
            "Remove step" => "Удалить шаг",
            "Consume BOM" => "Списать компоненты",
            "Add route step" => "Добавить шаг",
            "Operation ID" => "ID операции",
            "Assembly operation" => "Сборочная операция",
            "Output product ID" => "ID изделия на выходе",
            "Duration, ms or formula" => "Длительность, мс или формула",
            "Scrap probability or formula" => "Вероятность брака или формула",
            "Save operation" => "Сохранить операцию",
            "Equipment library" => "Библиотека оборудования",
            "Machine" => "Станок",
            "Name (optional)" => "Название (необязательно)",
            "Add to testbed" => "Добавить на имитационный стенд",
            "Stage" => "Ячейка",
            "Production cells" => "Производственные ячейки",
            "New cell" => "Новая ячейка",
            "Cell name" => "Название ячейки",
            "Output buffer capacity" => "Ёмкость выходного буфера, шт.",
            "Use as accumulator" => "Использовать как накопитель",
            "Accumulator capacity" => "Вместимость накопителя, шт.",
            "Capacity configured for this section" => {
                "Укажите число деталей, которое помещается на этом участке при выбранной раскладке."
            }
            "Testbed accumulator" => "Накопитель на стенде",
            "No link" => "Без привязки",
            "Accumulator unavailable" => "Накопитель недоступен",
            "Capacities match" => "Вместимости совпадают",
            "Capacities differ" => "Вместимости различаются",
            "Stand" => "Стенд",
            "Check the link to the testbed accumulator." => {
                "Проверьте привязку к накопителю на стенде."
            }
            "Set up an accumulator in the testbed conveyor properties." => {
                "Настройте накопитель в свойствах конвейера на стенде."
            }
            "Create cell" => "Создать ячейку",
            "Cell saved" => "Ячейка сохранена",
            "Buffer capacity" => "Вместимость буфера",
            "Save stage" => "Сохранить ячейку",
            "Duration override" => "Длительность на станке",
            "Scrap override" => "Вероятность брака на станке",
            "Assign operation" => "Назначить операцию",
            "Activate testbed recipe" => "Активировать рецепт на стенде",
            "Active recipe" => "Активный рецепт",
            "Order ID" => "ID задания",
            "Release time, ms" => "Время запуска, мс",
            "Save order" => "Сохранить задание",
            "Initial stock" => "Начальный запас",
            "Set stock" => "Задать запас",
            "component_released" => "Задание на компонент создано",
            "component_completed" => "Компонент выпущен",
            "component_scrap" => "Компонент забракован",
            "stock" => "Со склада",
            "output" => "Готовое изделие",
            "input" => "Исходный материал",
            "unassigned" => "Оборудование не назначено",
            "Components good" => "Компонентов выпущено",
            "Components scrap" => "Компонентов забраковано",
            "DES scenario" => "Сценарий DES",
            "DES results" => "Результаты DES",
            "Simulation experiment" => "Имитационный эксперимент",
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
            "Select results folder" => "Выберите папку для результатов",
            "Save files" => "Сохранить файлы",
            "Open revised scenario" => "Открыть новый сценарий",
            "Open folder" => "Открыть папку",
            "Could not open folder" => "Не удалось открыть папку",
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
            "maintenance_started" => "Начало ТО",
            "maintenance_finished" => "Завершение ТО",
            "machine_failed" => "Отказ центра",
            "repair_finished" => "Ремонт завершён",
            "operation_started" => "Обработка началась",
            "operation_completed" => "Обработка завершена",
            "ready_for_transfer" => "Готово к передаче",
            "unblocked" => "Узел освобождён",
            "buffer_accepted" => "Принято буфером",
            "good_output" => "Годный выпуск",
            "scrap" => "Брак",
            "PLC" => "ПЛК",
            "Save" => "Сохранить",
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
            "Functional automation diagram" => "Функциональная схема автоматизации",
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
            "Rename tag…" => "Переименовать тег…",
            "Rename tag" => "Переименовать тег",
            "Tag display name" => "Отображаемое имя тега",
            "Restore default tag name" => "Вернуть стандартное имя",
            "Save tag name" => "Сохранить имя",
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
            "Add equipment to the project?" => "Добавить оборудование в проект?",
            "Add equipment" => "Добавить оборудование",
            "Open cell" => "Открыть ячейку",
            "Open model" => "Открыть модель",
            "Place robot" => "Поставить робота",
            "Preview unavailable" => "Нет миниатюры",
            "Stations and staff" => "Станции и персонал",
            "Products" => "Изделия",
            "Import equipment…" => "Импорт оборудования…",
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
            "Save project" => "Сохранить проект",
            "Open project" => "Открыть проект",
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
            "Setup before first cycle" => "Переналадка перед первым циклом",
            "Setup time" => "Время переналадки",
            "Uniform setup time" => "Равномерное распределение от заданного времени",
            "Maximum setup time" => "Максимальное время",
            "Person required" => "Нужен человек",
            "Automatic setup" => "Автоматическая переналадка",
            "Technician" => "Наладчик",
            "Operator" => "Оператор",
            "Heated tank" => "Бак с подогревом",
            "Water circuit" => "Водяной контур",
            "Automation loops" => "Контуры ФСА",
            "Check PLC bindings" => "Проверить привязки ПЛК",
            "Broken PLC bindings" => "Оборванные привязки ПЛК",
            "Binding lost" => "Обрыв привязки",
            "Invalid PLC binding" => "Недопустимая привязка ПЛК",
            "PLC bindings are valid" => "Привязки ПЛК исправны",
            "No automation loops" => "Контуры ФСА ещё не добавлены",
            "Loop" => "Контур",
            "New loop" => "Новый контур",
            "Level control" => "Регулирование уровня",
            "High level alarm" => "Сигнализация высокого уровня",
            "Measurement tag" => "Тег измерения",
            "Equipment body" => "На аппарате",
            "Outlet port" => "Выходной порт",
            "Alarm tag" => "Тег сигнализации",
            "Command tag" => "Тег команды",
            "High threshold (%)" => "Верхний порог (%)",
            "Save loop" => "Сохранить контур",
            "Delete loop" => "Удалить контур",
            "Loop position already exists" => "Номер контура уже занят",
            "Choose measurement and target" => "Выберите измерение и назначение",
            "Choose tag" => "Выбрать тег",
            "SPDS FSA · Simplified" => "ФСА СПДС · упрощённая",
            "SPDS FSA · Expanded" => "ФСА СПДС · развёрнутая",
            "Controller cabinet · PLC" => "Щит контроллеров · ПЛК",
            "PLC tag bindings" => "Привязки к тегам ПЛК",
            "Loop table and PLC tags" => "Таблица контуров и тегов ПЛК",
            "Water temperature control" => "Регулирование температуры воды",
            "Condensate high level alarm" => "Сигнализация высокого уровня конденсата",
            "Working maximum" => "Рабочий максимум",
            "Process pipe" => "Трубопровод",
            "Signal line" => "Линия связи",
            "GOST 21.408-2013 · GOST 21.208-2013" => "ГОСТ 21.408-2013 · ГОСТ 21.208-2013",
            "Sheet" => "Лист",
            "Steam and condensate" => "Пар и конденсат",
            "Steam source" => "Источник пара",
            "Steam control valve" => "Паровой регулирующий клапан",
            "Steam trap" => "Конденсатоотводчик",
            "Condensate receiver" => "Приёмник конденсата",
            "Steam heat exchanger" => "Паровой теплообменник",
            "Steam to condensate" => "Пар → конденсат",
            "Steam inlet" => "Вход пара",
            "Steam outlet" => "Выход пара",
            "Condensate inlet" => "Вход конденсата",
            "Condensate outlet" => "Выход конденсата",
            "Steam water heating" => "Нагрев воды паром",
            "Heat water with steam and drain condensate" => "Нагрев воды с отводом конденсата",
            "Condensation pressure (kPa abs)" => "Давление конденсации (кПа абс.)",
            "Condensate capacity (kg)" => "Вместимость по конденсату (кг)",
            "Boundary pressure (kPa abs)" => "Давление среды (кПа абс.)",
            "Rated mass flow (kg/s)" => "Номинальный расход (кг/с)",
            "Mass flow (kg/s)" => "Массовый расход (кг/с)",
            "Water outlet temperature (°C)" => "Температура воды на выходе (°C)",
            "Steam flow (kg/s)" => "Расход пара (кг/с)",
            "Condensate flow (kg/s)" => "Расход конденсата (кг/с)",
            "Condensate level (%)" => "Уровень конденсата (%)",
            "Condensate level high" => "Высокий уровень конденсата",
            "Water heating (W)" => "Мощность нагрева воды (Вт)",
            "Condensate drain enabled" => "Отвод конденсата открыт",
            "Insufficient drain pressure difference" => "Недостаточный перепад давления на отводе",
            "Glycol circuit" => "Гликолевый контур",
            "Pneumatics" => "Пневматика",
            "Glycol buffer" => "Буфер гликоля",
            "Circulation pump" => "Циркуляционный насос",
            "Glycol cooler" => "Охладитель гликоля",
            "Compressed air source" => "Источник сжатого воздуха",
            "Air receiver" => "Ресивер",
            "3/2 air valve" => "Распределитель 3/2",
            "Air exhaust" => "Выхлоп в атмосферу",
            "Pneumatic cylinder" => "Пневмоцилиндр",
            "Secondary medium" => "Среда второго контура",
            "Propylene glycol 30%" => "Пропиленгликоль (30% по массе)",
            "Water" => "Вода",
            "Glycol outlet" => "Выход гликоля",
            "Glycol inlet" => "Вход гликоля",
            "Working port (A)" => "Рабочий порт (A)",
            "Exhaust port (R)" => "Выхлоп (R)",
            "Supply port (P)" => "Подача (P)",
            "Air outlet" => "Выход воздуха",
            "Air inlet" => "Вход воздуха",
            "Glycol cooling circuit" => "Охлаждение воды гликолем",
            "Cool water with a closed glycol loop" => {
                "Охлаждение воды замкнутым гликолевым контуром"
            }
            "Pneumatic pusher" => "Пневматический толкатель",
            "Charge a receiver and operate a spring-return cylinder" => {
                "Заполнение ресивера и работа цилиндра с пружинным возвратом"
            }
            "Glycol supply temperature (°C)" => "Температура подачи гликоля (°C)",
            "Glycol return temperature (°C)" => "Температура обратного гликоля (°C)",
            "Heat removed (W)" => "Отвод тепла (Вт)",
            "Mass flow (g/s)" => "Массовый расход (г/с)",
            "Exhaust flow (g/s)" => "Расход выхлопа (г/с)",
            "Absolute pressure (kPa)" => "Абсолютное давление (кПа)",
            "Buffer volume (L)" => "Объём буфера (л)",
            "Initial temperature (°C)" => "Начальная температура (°C)",
            "Cooling capacity (W)" => "Мощность охлаждения (Вт)",
            "Maximum absolute pressure (kPa)" => "Максимальное абсолютное давление (кПа)",
            "Maximum mass flow (g/s)" => "Максимальный массовый расход (г/с)",
            "Receiver volume (L)" => "Объём ресивера (л)",
            "Initial absolute pressure (kPa)" => "Начальное абсолютное давление (кПа)",
            "Supply orifice (mm²)" => "Сечение подачи (мм²)",
            "Exhaust orifice (mm²)" => "Сечение выхлопа (мм²)",
            "Bore (m)" => "Диаметр поршня (м)",
            "Dead volume (L)" => "Мёртвый объём (л)",
            "Spring preload (N)" => "Преднатяг пружины (Н)",
            "Spring stiffness (N/m)" => "Жёсткость пружины (Н/м)",
            "Damping (N·s/m)" => "Коэффициент демпфирования (Н·с/м)",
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
            "Reinforced table" => "Усиленный стол",
            "Width (m)" => "Ширина (м)",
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
            "Catalog equipment" => "Оборудование каталога",
            "Inspect, lift, palletize and store loads" => {
                "Осмотр, подъём, укладка на паллету и хранение грузов"
            }
            "RFID reader" => "RFID-считыватель",
            "Machine vision sensor" => "Датчик машинного зрения",
            "Incremental encoder" => "Инкрементальный энкодер",
            "Elevator" => "Лифт",
            "Palletizer" => "Паллетайзер",
            "Stacker crane and rack" => "Складской кран со стеллажом",
            "Pallet" => "Паллета",
            "Aim the antenna along local +X at the path of tagged loads." => {
                "Направьте антенну локальной осью +X на путь грузов с метками."
            }
            "Aim local +X at the inspection zone with a clear line of sight." => {
                "Направьте локальную ось +X в зону осмотра без препятствий."
            }
            "Place the encoder beside a belt or driven roller conveyor." => {
                "Установите энкодер рядом с ленточным или приводным роликовым конвейером."
            }
            "Align conveyors with the platform at the required elevations." => {
                "Совместите конвейеры с платформой на нужных отметках высоты."
            }
            "Feed boxes on the negative local X side and place a pallet on the positive side." => {
                "Подавайте коробки со стороны локальной −X, паллету поставьте со стороны +X."
            }
            "Place a load on the exchange deck beside the carriage rail. Rack slots are numbered from the lower left." => {
                "Поставьте груз на площадку обмена у рельса каретки. Нумерация ячеек начинается с нижней левой."
            }
            "RFID tag present" => "RFID-метка в поле антенны",
            "RFID identifier" => "Идентификатор RFID-метки",
            "RFID memory word" => "Слово памяти RFID",
            "RFID word to write" => "Слово для записи в RFID",
            "Write RFID memory" => "Записать в память RFID",
            "RFID write succeeded" => "Запись RFID успешна",
            "Vision item present" => "Изделие в зоне осмотра",
            "Vision product class" => "Класс изделия",
            "Vision depth (m)" => "Длина изделия (м)",
            "Vision height (m)" => "Высота изделия (м)",
            "Vision width (m)" => "Ширина изделия (м)",
            "Vision reject detected" => "Обнаружен брак",
            "Zero encoder" => "Обнулить энкодер",
            "Encoder mounted" => "Энкодер связан с конвейером",
            "Encoder count" => "Счётчик энкодера",
            "Encoder channel A" => "Канал A энкодера",
            "Encoder channel B" => "Канал B энкодера",
            "Encoder speed (m/s)" => "Скорость по энкодеру (м/с)",
            "Lift setpoint (m)" => "Уставка подъёма (м)",
            "Lift rollers forward" => "Ролики лифта вперёд",
            "Lift rollers reverse" => "Ролики лифта назад",
            "Lift elevation (m)" => "Высота платформы (м)",
            "Lift at lower limit" => "Лифт в нижнем положении",
            "Lift at upper limit" => "Лифт в верхнем положении",
            "Lift moving" => "Лифт движется",
            "Lift load present" => "Груз на платформе лифта",
            "Place next box" => "Уложить следующую коробку",
            "Discharge pallet" => "Вывести паллету",
            "Pallet present" => "Паллета на платформе",
            "Palletizer box present" => "Коробка на входе укладчика",
            "Palletizer busy" => "Укладчик занят",
            "Palletizer blocked" => "Укладка заблокирована",
            "Pallet loaded" => "Паллета заполнена",
            "Boxes on pallet" => "Коробок на паллете",
            "Rack slot" => "Номер ячейки стеллажа",
            "Store rack load" => "Убрать груз в ячейку",
            "Retrieve rack load" => "Выдать груз из ячейки",
            "Exchange deck occupied" => "Площадка обмена занята",
            "Selected rack slot occupied" => "Выбранная ячейка занята",
            "Stacker crane busy" => "Складской кран занят",
            "Stacker crane blocked" => "Складской кран заблокирован",
            "Crane carriage X (m)" => "Координата каретки X (м)",
            "Crane carriage Y (m)" => "Высота каретки Y (м)",
            "Crane fork Z (m)" => "Координата вил Z (м)",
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
            "setting_up" => "Переналадка",
            "waiting_staff" => "Ожидание сотрудника",
            "Setup progress (%)" => "Ход переналадки (%)",
            "Highlight access zones" => "Подсветка зон доступа",
            "Advisory only. Not a safety assessment." => "Справочно. Не является оценкой безопасности.",
            "Accessible" => "Есть проход",
            "Robot zone with access" => "Есть проход к роботу",
            "Enclosed, no access found" => "Проход не найден",
            "Collaborative robot" => "Коллаборативный робот",
            "Open access to robot work zone" => "Свободный доступ персонала в рабочую зону робота",
            "No route to machine" => "Нет прохода к станку",
            "Walking" => "В пути",
            "offset_x" => "Смещение по X (м)",
            "offset_z" => "Смещение по Z (м)",
            "turn_deg" => "Поворот сотрудника (°)",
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

    #[cfg(feature = "studio")]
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
