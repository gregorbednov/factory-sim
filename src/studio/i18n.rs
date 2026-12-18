#[cfg(feature = "studio")]
use chrono::Weekday;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[cfg_attr(not(target_arch = "wasm32"), derive(clap::ValueEnum))]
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
            "Robot experiment" => "Опыт с роботом",
            "effort_limited_velocity_servo" => "Регулятор скорости с ограничением усилия",
            "ideal_joint_velocity" => "Идеальное управление скоростью осей",
            "kinematic_joint_motion" => "Кинематическое движение осей",
            "passive_rigid_body" => "Пассивная динамика твёрдого тела",
            "Robot catalog" => "Каталог роботов",
            "Main catalog" => "Основной каталог",
            "Model passport" => "Паспорт модели",
            "limit" => "предел",
            "Unloaded reference cycle" => "Эталонный цикл без нагрузки",
            "Cycle duration by integration step" => "Длительность цикла при изменении шага",
            "Within cycle tolerance" => "В пределах допуска по длительности",
            "Outside cycle tolerance" => "Превышен допуск по длительности",
            "Peak flange differences at equal times" => {
                "Максимальные расхождения позы фланца в одинаковые моменты времени"
            }
            "µs" => "мкс",
            "mm" => "мм",
            "m" => "м",
            "External geometry calibration" => "Экспериментальная калибровка геометрии",
            "Adjacent joint axis spacing" => "Расстояния между соседними осями",
            "Five nominal separations compared with two fitted MDH models of one robot. Largest deviation from nominal: 0.343 mm. The two fits differ by up to 0.422 mm." => {
                "Пять номинальных расстояний сопоставлены с двумя калибровками одного экземпляра. Максимальное отклонение от номинала — 0,343 мм. Разность оценок двух калибровок достигает 0,422 мм."
            }
            "Parameter source" => "Источник параметров",
            "Subsystem validation" => "Валидация подсистем",
            "Validation unknown" => "Валидация неизвестна",
            "Experimental" => "Экспериментально",
            "Archive" => "Архив",
            "Kinematic only" => "Только кинематика",
            "Nominal link and tool poses" => "Номинальные позы звеньев и инструмента",
            "Position-only inverse kinematics" => "Обратная кинематика по положению TCP",
            "V2 · 11/12 reachable positions solved from home, 12/12 from nearby seeds (0.1 mm tolerance)" => {
                "V2 · Из нулевой позы достигнуты 11 из 12 целей, из близкой конфигурации — все 12 (допуск 0,1 мм)"
            }
            "V2 · 12/12 reachable positions solved from home, 12/12 from nearby seeds (0.1 mm tolerance)" => {
                "V2 · Из нулевой позы достигнуты 12 из 12 целей, из близкой конфигурации — все 12 (допуск 0,1 мм)"
            }
            "The J3 interval in the manufacturer URDF spans 283 degrees. The data sheet lists 430 degrees. Hardware drive limits and the loaded workspace are unverified." => {
                "В URDF производителя диапазон J3 составляет 283°, в техническом листе указан диапазон 430°. Предельные моменты приводов и рабочая зона под нагрузкой требуют проверки."
            }
            "The nominal model totals 31.26 kg. The data sheet specifies 33.1 kg with cable. The base mass is uncertain and the elbow is limited to ±180° in the model." => {
                "Сумма масс в модели составляет 31,26 кг, паспортная масса с кабелем — 33,1 кг. Масса основания неопределённа. Локтевая ось в модели ограничена диапазоном ±180°."
            }
            "Manufacturer payload diagram (SW5.19)" => "Диаграмма нагрузки производителя (SW5.19)",
            "Rated payload at flange offset" => {
                "Допустимая масса при смещении центра масс от фланца"
            }
            "SW5.19 diagram for combined tool and part mass, 0–800 mm. Load-dependent controller accelerations and extended tool-down operation are unverified." => {
                "Диаграмма SW5.19 для общей массы инструмента и детали при смещении 0–800 мм. Требуют проверки ускорения контроллера под нагрузкой и работа с увеличенным вылетом при положении груза под фланцем."
            }
            "Manufacturer dynamics table" => "Динамические параметры производителя",
            "CAD mass and inertia calculation" => "Расчёт масс и моментов инерции по CAD",
            "Wrist rigid-body dynamics" => "Динамика запястья",
            "Unverified. If the wrist mass lies within the collision mesh hull, the three packaged moments of inertia exceed their geometric upper bounds by factors of 14.6 to 16.2." => {
                "Не подтверждена. Если масса запястья находится внутри выпуклой оболочки коллизионной сетки, моменты инерции в пакете превышают геометрические верхние границы по трём осям в 14,6–16,2 раза."
            }
            "Last reviewed" => "Последняя проверка",
            "Manufacturer specifications" => "Технические характеристики производителя",
            "Package license declaration" => "Лицензия в манифесте пакета",
            "Repository license text" => "Текст лицензии репозитория",
            "Upstream zero pose" => "Нулевая поза исходной модели",
            "Static wrist load" => "Статическая нагрузка на запястье",
            "6 kg at 250 mm along the flange axis: J5 load inertia at home is 0.6598 kg·m² (limit 0.47). Static load moments were compared with Pinocchio in 13 poses." => {
                "Груз 6 кг со смещением 250 мм вдоль оси фланца даёт инерцию нагрузки на J5 в начальной позе 0,6598 кг·м² при пределе 0,47. Статические моменты сверены с Pinocchio в 13 позах."
            }
            "Moving payload torque" => "Суставные моменты от движущегося груза",
            "2 kg eccentric load, 2 s trajectory, 41 samples. Maximum difference from Pinocchio across six joints: 4.59 µN·m." => {
                "Груз 2 кг со смещённым центром масс, траектория 2 с, 41 отсчёт. Максимальное расхождение с Pinocchio по шести осям — 4,59 мкН·м."
            }
            "Ballbar measurements for this model (figure 3); hardware comparison pending" => {
                "Измерения Ballbar для этой модели (рисунок 3). Сопоставление с моделью предстоит выполнить."
            }
            "2 kg eccentric load, 2 s trajectory, 41 samples. Maximum difference from Pinocchio across six joints: 5.43 µN·m." => {
                "Груз 2 кг со смещённым центром масс, траектория 2 с, 41 отсчёт. Максимальное расхождение с Pinocchio по шести осям — 5,43 мкН·м."
            }
            "Ballbar measurements for this model (figure 4); hardware comparison pending" => {
                "Измерения Ballbar для этой модели (рисунок 4). Сопоставление с моделью предстоит выполнить."
            }
            "Ballbar path measurements" => "Измерения траектории прибором Ballbar",
            "Flange sensor measurements" => "Измерения датчика на фланце",
            "UR5e transfer measurements" => "Измерения переноса детали на UR5e",
            "Controller torque targets" => "Задания момента контроллера",
            "Bare arm versus RTDE targets in one transfer: shoulder and elbow RMS errors of 5.54 and 4.88 Nm" => {
                "Перенос детали, модель руки без нагрузки. СКО относительно задания момента контроллера для плеча и локтя составляет 5,54 и 4,88 Н·м"
            }
            "Reference cell gripper" => "Захват эталонной ячейки",
            "Spring-damper grip with free part rotation. The 0.1 kg blank completed the cycle at a 20 N limit; capture failed at 0.5 N and retention failed at 1.01 N." => {
                "Упругий захват с демпфированием допускает свободное вращение детали. Заготовка массой 0,1 кг прошла цикл при пределе усилия 20 Н. При 0,5 Н захват не состоялся, при 1,01 Н удерживаемая деталь сорвалась."
            }
            "Reference cell trajectory" => "Траектория эталонной ячейки",
            "At a 6 ms robot scan, refining the physics step from 0.5 to 0.25 ms shifted release by 30 ms. In samples taken every 60 ms, the largest part-position difference was 10.40 mm at 3.18 s and the largest orientation difference was 3.48° at 4.26 s." => {
                "При периоде робота 6 мс уменьшение шага физики с 0,5 до 0,25 мс задержало отпускание детали на 30 мс. По отсчётам через 60 мс наибольшее расхождение по положению детали составило 10,40 мм на отметке 3,18 с, по ориентации — 3,48° на отметке 4,26 с."
            }
            "The base mass is uncertain. Its inertia is calculated as a solid cylinder. The reference cell gripper and its force limit have no hardware calibration." => {
                "Масса основания неопределённа. Его инерция рассчитана для сплошного цилиндра. Для захвата эталонной ячейки и предела его усилия отсутствует калибровка по реальному оборудованию."
            }
            "UR5e reference cell cycle" => "Цикл эталонной ячейки UR5e",
            "Simulated transfer with ideal joint velocities: 4.190 s at 1, 0.5 and 0.25 ms with a 5 ms robot scan" => {
                "Перенос в симуляторе при идеальном управлении скоростью. Цикл занял 4,190 с на шагах 1, 0,5 и 0,25 мс при периоде робота 5 мс"
            }
            "Recorded arm supply power" => "Мощность питания руки по журналу",
            "Held-out transfer: 917.79 J measured, 926.36 J estimated from controller torque, current and speed targets" => {
                "Контрольный перенос. По питанию руки измерено 917,79 Дж, оценка по заданиям момента, тока и скорости контроллера — 926,36 Дж"
            }
            "Controller-reported TCP velocity" => "Скорость TCP по данным контроллера",
            "Held-out transfer, 2250 samples. RMS difference from controller TCP velocity: 0.288 mm/s linear with fixed tool alignment and 0.001194 rad/s angular." => {
                "Контрольный перенос, 2250 отсчётов. СКО относительно скорости TCP контроллера составило 0,288 мм/с для линейной скорости с постоянной поправкой инструмента и 0,001194 рад/с для угловой."
            }
            "Controller-reported TCP pose" => "Поза TCP по данным контроллера",
            "Held-out UR5e RTDE trace, 2250 samples: RMS 1.472 mm nominal, 0.358 mm after fixed tool alignment" => {
                "Контрольный прогон UR5e по RTDE, 2250 отсчётов. СКО положения 1,472 мм для номинальной модели и 0,358 мм с постоянной поправкой инструмента"
            }
            "V2 · Tool pose and six link centers of mass compared with manufacturer DH parameters in 1013 nominal configurations" => {
                "V2 · Поза инструмента и центры масс шести звеньев сверены с параметрами Денавита — Хартенберга производителя в 1013 номинальных конфигурациях"
            }
            "Point P matches drawing-based kinematics in 250 poses. Radial reach 926.814 mm and maximum height 1216.814 mm. Self-collision and tilted mounting remain unverified." => {
                "Положение точки P сверено с расчётом по чертежу в 250 позах. Вылет 926,814 мм, максимальная высота 1216,814 мм. Самопересечения и наклонный монтаж требуют проверки."
            }
            "Reachability" => "Достижимость",
            "V2 · Nominal link and TCP poses in 1031 configurations" => {
                "V2 · Позы звеньев и TCP в 1031 конфигурации номинальной модели"
            }
            "Nominal wrist center: seven ABB table positions within 0.90 mm; height differs by 20.27 mm at D and 19.73 mm at H" => {
                "Центр запястья: семь табличных поз ABB в пределах 0,90 мм. Расхождение по высоте в точке D — 20,27 мм, в H — 19,73 мм"
            }
            "Nominal geometry" => "Номинальная геометрия",
            "Unverified · 876 intersecting facet pairs on the base and links 1, 2 and 4" => {
                "Не подтверждено · 876 пересекающихся пар граней в сетках основания и звеньев 1, 2 и 4"
            }
            "Nonadjacent mesh surfaces intersect in 57 of 257 sampled poses. Hardware collision prediction is unverified." => {
                "В 57 из 257 проверенных поз пересекаются поверхности сеток несоседних звеньев. Прогноз столкновений на реальном оборудовании требует проверки."
            }
            "Nonadjacent mesh surfaces intersect in 57 of 257 sampled poses. Both Coal and CGAL found intersections at all 64 combinations of joint limits. Hardware collision prediction is unverified." => {
                "В 57 из 257 проверенных поз пересекаются поверхности сеток несоседних звеньев. Прогноз столкновений на реальном оборудовании требует проверки. Во всех 64 сочетаниях пределов суставов пересечения подтверждены Coal и CGAL."
            }
            "Nonadjacent mesh surfaces intersect in 94 of 257 sampled poses. Hardware collision prediction is unverified." => {
                "В 94 из 257 проверенных поз пересекаются поверхности сеток несоседних звеньев. Прогноз столкновений на реальном оборудовании требует проверки."
            }
            "Nonadjacent mesh surfaces intersect in 94 of 257 sampled poses. Both Coal and CGAL found intersections at all 64 combinations of joint limits. Hardware collision prediction is unverified." => {
                "В 94 из 257 проверенных поз пересекаются поверхности сеток несоседних звеньев. Прогноз столкновений на реальном оборудовании требует проверки. Во всех 64 сочетаниях пределов суставов пересечения подтверждены Coal и CGAL."
            }
            "Collision prediction" => "Прогноз столкновений",
            "Passive motion at the J3 stop" => "Пассивное движение при достижении упора J3",
            "During simulated free fall, J5 exceeded its URDF speed limit by 4.25 to 17.77 rad/s on the first tick constrained by the J3 stop (four integration steps)." => {
                "При свободном падении в симуляции скорость J5 превысила предел URDF на 4,25–17,77 рад/с в первый такт действия упора J3. Проверено на четырёх шагах интегрирования."
            }
            "Unloaded round-trip cycle" => "Цикл движения к цели и обратно без нагрузки",
            "1 to 0.5 ms: simulated cycle changed from 1.052 to 1.000 s (4.94%, limit 1%). Largest peak torque change: 0.154% (limit 5%)." => {
                "При уменьшении шага с 1 до 0,5 мс цикл сократился с 1,052 до 1,000 с (4,94% при допуске 1%). Наибольшее изменение пикового момента по осям составило 0,154% при допуске 5%."
            }
            "1 to 0.5 ms: simulated cycle changed from 1.052 to 1.000 s (4.94%, limit 1%). Largest peak torque change: 0.160% (limit 5%)." => {
                "При уменьшении шага с 1 до 0,5 мс цикл сократился с 1,052 до 1,000 с (4,94% при допуске 1%). Наибольшее изменение пикового момента по осям составило 0,160% при допуске 5%."
            }
            "Controlled motion convergence" => "Сходимость движения с обратной связью",
            "1 to 0.5 ms: settling time changed 6.82% (limit 1%), peak torque at most 0.155% (limit 5%)" => {
                "Шаг от 1 до 0,5 мс. Время установления изменилось на 6,82% при допуске 1%, пиковый момент — максимум на 0,155% при допуске 5%"
            }
            "1 to 0.5 ms: settling time changed 6.46% (limit 1%), peak torque at most 0.165% (limit 5%)" => {
                "Шаг от 1 до 0,5 мс. Время установления изменилось на 6,46% при допуске 1%, пиковый момент — максимум на 0,165% при допуске 5%"
            }
            "Unloaded joint motion" => "Движение без нагрузки",
            "V2 · Compared with Pinocchio at 0–80 ms" => {
                "V2 · Сверено с Pinocchio на интервале 0–80 мс"
            }
            "Joint torques and accelerations" => "Моменты и ускорения суставов",
            "V2 · 65 unloaded states, joint speeds up to 1 rad/s and accelerations up to 1 rad/s²" => {
                "V2 · 65 состояний без нагрузки, скорости до 1 рад/с, ускорения до 1 рад/с²"
            }
            "Tool forces and moments" => "Силы и моменты на инструменте",
            "V2 · Six unit loads at tool0 in 65 configurations" => {
                "V2 · Шесть единичных нагрузок в системе tool0 в 65 конфигурациях"
            }
            "Attached tool and part" => "Закреплённый инструмент и деталь",
            "V2 · Three fixed load assemblies, initial acceleration and position at 40 ms" => {
                "V2 · Три варианта закреплённой нагрузки, начальное ускорение и положение через 40 мс"
            }
            "Passive mechanical energy" => "Механическая энергия при свободном движении",
            "Step convergence checked from 2 to 0.25 ms at 20, 40 and 80 ms" => {
                "Проверена сходимость при шагах от 2 до 0,25 мс в моменты 20, 40 и 80 мс"
            }
            "Package lacks link inertias. The published GP7 segment 6 tensor (Mlinarič 2024, table 3.3) is physically invalid. Drive torque ratings remain unverified." => {
                "В пакете отсутствуют инерции звеньев. Опубликованный тензор шестого звена GP7 физически недопустим (Mlinarič, 2024, табл. 3.3). Предельные моменты приводов требуют проверки."
            }
            "Rated payload is 6 kg. Loads above 6 kg up to 6.7 kg require reduced load-center distances, favorable supplementary loads and individual verification with KUKA. Drive torque curves, gearbox ratios and the complete load envelope are unverified." => {
                "Номинальная нагрузка 6 кг. Для масс свыше 6 и до 6,7 кг требуются уменьшенное смещение центра масс, благоприятные дополнительные нагрузки и индивидуальная проверка с KUKA. Моментные характеристики приводов, передаточные отношения и полная нагрузочная диаграмма требуют проверки."
            }
            "V2 · Initial acceleration compared with Pinocchio" => {
                "V2 · Начальное ускорение сверено с Pinocchio"
            }
            "Unloaded from rest in the nominal pose, first 1 ms" => {
                "Без нагрузки, из покоя в номинальной позе, первая миллисекунда"
            }
            "Contact experiments" => "Контактные испытания",
            "Unverified · 198 intersecting facet pairs on link 2" => {
                "Не подтверждено · 198 пересекающихся пар граней в сетке звена 2"
            }
            "Unverified · 4161 intersecting facet pairs on links 2 and 4" => {
                "Не подтверждено · 4161 пересекающаяся пара граней в сетках звеньев 2 и 4"
            }
            "Unverified" => "Не подтверждено",
            "Unavailable" => "Недоступно",
            "Supported" => "Поддерживается",
            "PLC programming" => "Программирование ПЛК",
            "Hardware cycle time" => "Время цикла оборудования",
            "Energy consumption" => "Энергопотребление",
            "Factory Sim joint controller and Nautilus PLC" => {
                "Приводы под управлением Factory Sim, ПЛК Nautilus"
            }
            "Geometry" => "Геометрия",
            "Kinematics" => "Кинематика",
            "Rigid-body dynamics" => "Динамика твёрдых тел",
            "Drives" => "Приводы",
            "Contacts" => "Контакты",
            "Payload" => "Полезная нагрузка",
            "Controller" => "Контроллер",
            "Cycle time" => "Время цикла",
            "Unloaded arm from rest in the nominal pose, constant effort, 0–80 ms" => {
                "Без нагрузки, из состояния покоя в номинальной позе, постоянный момент, 0–80 мс"
            }
            "CAD masses total 18.146 kg including the base. The cable harness was omitted. Link 6 uses a simplified inertia. All six drive effort limits are zero." => {
                "Масса по CAD с основанием составляет 18,146 кг. Кабельный жгут исключён из расчёта. Для шестого звена задан упрощённый тензор инерции. Пределы момента всех шести приводов равны нулю."
            }
            "Link masses total 18.146 kg. All six effort limits are zero." => {
                "Сумма масс звеньев 18,146 кг. Пределы момента всех шести осей равны нулю."
            }
            "Link inertias are missing. All six effort limits are zero." => {
                "Инерции звеньев отсутствуют. Пределы момента всех шести осей равны нулю."
            }
            "Link inertias are missing. All six effort limits are zero. The upstream package declares BSD while its bundled repository license says Apache-2.0. The terms for these meshes remain unresolved." => {
                "Инерции звеньев отсутствуют. Пределы момента всех шести осей равны нулю. В манифесте исходного пакета указана BSD, в приложенном файле лицензии репозитория — Apache-2.0. Условия для геометрических сеток требуют уточнения."
            }
            "Link inertias are missing. Drive effort provenance is unknown." => {
                "Инерции звеньев отсутствуют. Источник пределов момента неизвестен."
            }
            "Drive effort limits come from the manufacturer model. Hardware torque curves are unknown." => {
                "Пределы момента взяты из модели FANUC. Моментные характеристики реальных приводов неизвестны."
            }
            "The base mass is uncertain. Its inertia is calculated as a solid cylinder." => {
                "Масса основания неопределённа. Его инерция рассчитана для сплошного цилиндра."
            }

            "Unsuccessful replications" => "Неуспешные прогоны",
            "Review measurements including unsuccessful runs in DES" => {
                "Открыть замеры в DES, включая неуспешные прогоны"
            }
            "Review measurements in DES" => "Открыть замеры в DES",
            "Tick" => "Такт",
            "Configured fault conflicts with the new range" => {
                "Настроенный отказ несовместим с новым диапазоном"
            }
            "Replay fault conflicts with the new range" => {
                "Отказ в записи повтора несовместим с новым диапазоном"
            }
            "Controllers disabled after binding removal" => {
                "Контроллеры отключены после удаления привязок"
            }
            "Disabled controllers" => "Отключённые контроллеры",
            "Replication" => "Репликация",
            "Completed" => "Завершено",
            "Task success" => "Доля успешных заданий",
            "Mean wait, ticks" => "Среднее ожидание, такты",
            "Good output per hour" => "Годных изделий в час",
            "Replications" => "Репликации",
            "Embedded controllers" => "Встроенные контроллеры",
            #[cfg(feature = "studio")]
            "Project signals" => "Сигналы проекта",
            #[cfg(feature = "studio")]
            "Signal name" => "Имя сигнала",
            #[cfg(feature = "studio")]
            "Add project signal" => "Добавить сигнал проекта",
            #[cfg(feature = "studio")]
            "Remove the signal and its bindings" => "Удалить сигнал и его привязки",
            #[cfg(feature = "studio")]
            "Unit (optional)" => "Единица измерения (необязательно)",
            #[cfg(feature = "studio")]
            "Initial value" => "Начальное значение",
            "Add embedded controller" => "Добавить встроенный ПЛК",
            "Remove controller" => "Удалить контроллер",
            "Period, ticks" => "Период, такты",
            "Backend" => "Бэкенд",
            "Load program" => "Загрузить программу",
            #[cfg(feature = "studio")]
            "Check controller configuration" => "Проверить конфигурацию ПЛК",
            #[cfg(feature = "studio")]
            "Controller configuration passed" => "Конфигурация ПЛК прошла проверку",
            #[cfg(feature = "studio")]
            "Simulation clock" => "Модельное время",
            #[cfg(feature = "studio")]
            "On controller error" => "При ошибке ПЛК",
            #[cfg(feature = "studio")]
            "Stop simulation" => "Остановить симуляцию",
            #[cfg(feature = "studio")]
            "Hold outputs and disable" => "Удержать выходы и отключить ПЛК",
            #[cfg(feature = "studio")]
            "Controller draft" => "Черновик контроллера",
            #[cfg(feature = "studio")]
            "Controller disabled" => "Контроллер отключён",
            #[cfg(feature = "studio")]
            "Last PLC scan, tick" => "Такт последнего скана ПЛК",
            #[cfg(feature = "studio")]
            "Watch PLC variables" => "Наблюдать переменные ПЛК",
            #[cfg(feature = "studio")]
            "Reading PLC variables" => "Чтение переменных ПЛК",
            #[cfg(feature = "studio")]
            "Variables sampled at PLC tick" => "Такт снимка переменных ПЛК",
            #[cfg(feature = "studio")]
            "No local scalar variables" => "Нет локальных скалярных переменных",
            #[cfg(feature = "studio")]
            "Local variables unavailable" => "Локальные переменные недоступны",
            #[cfg(feature = "studio")]
            "Waiting for first PLC scan" => "Ожидание первого скана ПЛК",
            #[cfg(feature = "studio")]
            "Export ST and open externally" => "Сохранить ST и открыть во внешнем редакторе",
            #[cfg(feature = "studio")]
            "ST libraries" => "Библиотеки ST",
            #[cfg(feature = "studio")]
            "ST library" => "Библиотека ST",
            #[cfg(feature = "studio")]
            "Import ST library" => "Импортировать библиотеку ST",
            #[cfg(feature = "studio")]
            "Remove ST library" => "Удалить библиотеку ST",
            #[cfg(feature = "studio")]
            "IEC tasks" => "Задачи IEC",
            #[cfg(feature = "studio")]
            "Add IEC task" => "Добавить задачу IEC",
            #[cfg(feature = "studio")]
            "Remove IEC task" => "Удалить задачу IEC",
            #[cfg(feature = "studio")]
            "Initial PLC variables" => "Начальные значения переменных ПЛК",
            #[cfg(feature = "studio")]
            "Add initial value" => "Добавить начальное значение",
            #[cfg(feature = "studio")]
            "Remove initial value" => "Удалить начальное значение",
            #[cfg(feature = "studio")]
            "PLC signal bindings" => "Привязки сигналов ПЛК",
            #[cfg(feature = "studio")]
            "PLC input" => "Вход ПЛК",
            #[cfg(feature = "studio")]
            "PLC output" => "Выход ПЛК",
            #[cfg(feature = "studio")]
            "Start" => "Начнём",
            #[cfg(feature = "studio")]
            "Create a project, open existing or explore an example solutions." => {
                "Создать проект, открыть существующий или исследовать примеры проектов."
            }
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
            "All examples" => "Все примеры",
            "Undo" => "Отменить",
            "Redo" => "Повторить",
            "Machining, inspection and robot sorting" => "Обработка, контроль и сортировка роботом",
            "Material handoff between two machines" => "Передача детали между двумя станками",
            "Conveyors, sensors and parcel sorting" => "Конвейеры, датчики и сортировка посылок",
            "Align parts along a conveyor" => "Выравнивание изделий на конвейере",
            "Control water level and temperature" => "Управление уровнем и температурой воды",
            "Treat, heat and bottle water" => "Подготовка, нагрев и розлив воды",
            "Simulation controls" => "Управление симуляцией",
            "Water solver" => "Расчёт воды",
            "Module…" => "Модуль…",
            "Step 250 ms" => "Шаг 250 мс",
            "Step 500 ms" => "Шаг 500 мс",
            "The shorter step updates DWSIM readings more frequently." => {
                "При коротком шаге показания DWSIM обновляются чаще."
            }
            "Use DWSIM" => "Включить DWSIM",
            "DWSIM module not found" => "Модуль DWSIM не найден",
            "Install DWSIM or select the worker DLL." => "Установите модуль DWSIM или укажите путь к его DLL.",
            "Automatic DWSIM migration found no supported liquid circuit." => {
                "При автопереносе в DWSIM не найдено поддерживаемых жидкостных контуров."
            }
            "DWSIM calculates supported circuits. Other circuits use the FactorySim solver." => {
                "Поддерживаемые контуры рассчитывает DWSIM. Остальные контуры рассчитывает FactorySim."
            }
            "Defaults applied during DWSIM migration" => {
                "Параметры по умолчанию при переносе в DWSIM"
            }
            "Select DWSIM worker…" => "Выбрать модуль DWSIM…",
            "Built-in solver" => "Встроенный расчёт",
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
            "Import all" => "Импортировать всё",
            "Choose source or sink" => "Выберите источник или потребителя",
            "Add to route" => "Добавить на карту",
            "The route has no room" => "В карте не хватает места",
            "Cards required" => "Требуется карточек",
            "Cards the route holds" => "Допустимо в карте",
            "Quantity on next arrow" => "Количество на новой стрелке",
            "The cards determine the product when possible." => {
                "Изделие определяется по карточкам или выбирается после соединения."
            }
            "Choose a product" => "Выбрать изделие",
            "Or enter a product code" => "Или введите код изделия",
            "Connect cards" => "Соединить",
            "Different products. Insert an operation between these cards." => {
                "Изделия различаются. Между карточками нужна операция"
            }
            "Use letters, digits, hyphens or underscores." => {
                "Для кода используйте буквы, цифры, дефис или подчёркивание."
            }
            "Product set by a material card" => "Код задан карточкой материала",
            "specify a valid product and quantity on each arrow" => {
                "Проверьте код изделия и количество на стрелке (от 1 до 100 000)."
            }
            "technological route contains a cycle" => {
                "Эта стрелка замыкает цикл. Для повторной обработки добавьте отдельное посещение операции."
            }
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
            "Select a testbed library type in the node properties" => {
                "Выберите тип из библиотеки в свойствах узла."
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
            "Open routes" => "К маршрутам",
            "add a source and a consumer to the route" => {
                "Маршрут не готов к расчёту. Соедините карточки заготовки и изделия через нужные операции."
            }
            "each source port has one outgoing arrow" => {
                "Соедините каждый выход заготовки ровно с одним входом."
            }
            "connect the consumer" => "Подключите вход изделия к маршруту.",
            "assembly needs all component arrows and one output" => {
                "Для сборки нужны хотя бы два входа компонентов и один выход."
            }
            "each machining pair needs one input and at least one output" => {
                "Для обработки нужен один вход и хотя бы один выход в каждой паре."
            }
            "Build a product route" => "Маршрут изделия",
            "Equipment links describe the line. Route cards come from blanks, assigned operations and finished products." => {
                "Связи оборудования описывают линию. Для маршрута нужны заготовки, назначенные операции и изделия."
            }
            "Add missing blanks and products via Set up the route." => {
                "Добавьте недостающие заготовки и изделия через «Состав маршрута»."
            }
            "Add a blank" => "Добавить заготовку",
            "Add a product" => "Добавить изделие",
            "Assign an operation" => "Назначить операцию",
            "Show equipment" => "К оборудованию",
            "Connect the output of one card to the input of the next." => {
                "Соедините выход одной карточки со входом следующей."
            }
            "Add a source and a consumer to the equipment diagram." => {
                "Добавьте источник и потребителя на схему оборудования."
            }
            "No route output yet" => "Выход маршрута ещё не задан",
            "Connect a product to the route before planning output." => {
                "Подключите изделие на вкладке «Маршруты», чтобы планировать выпуск."
            }
            "This machine" => "Этот станок",
            "Shared operation" => "Общая операция",
            "Available operations" => "Доступные операции",
            "Create operation" => "Создать операцию",
            "Assign" => "Назначить",
            "Machine setup" => "Наладка",
            "Service" => "Сервис",
            "Used by equipment" => "Назначения на оборудование",
            "The catalog sets defaults for all assigned equipment." => {
                "Значения по умолчанию для всех назначенных станков."
            }
            "No matching operations" => "Совпадений нет",
            "No compatible equipment" => "Нет совместимого оборудования",
            "Scrap calculation" => "Расчёт брака",
            "Production calendar" => "Календарь и ТО",
            "Line variants" => "Варианты линии",
            "New order" => "Новый заказ",
            "Route parameters" => "Параметры маршрута",
            "Set up the route" => "Состав маршрута",
            "No compatible operations. Create one in the catalog." => {
                "Создайте подходящую операцию в каталоге."
            }
            "Equipment from the testbed" => "Оборудование со стенда",
            "No eligible equipment on the testbed" => "На стенде нет подходящего оборудования",
            "Start with an empty diagram" => "Начать с пустой схемы",
            "Add selected" => "Добавить выбранное",
            "Add all" => "Добавить всё",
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
            "Double-click to rename" => "Двойной щелчок для переименования",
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
            "Set up a calendar in Orders to use shifts and working weeks." => "Чтобы использовать смены и рабочие недели, задайте график в «Заказах».",
            "Maintenance duration" => "Длительность ТО",
            "Maintenance must end after it starts" => "Укажите окончание позже начала ТО",
            "Constant" => "Постоянная",
            "Normal" => "Нормальное",
            "Uniform" => "Равномерное",
            "Data series" => "Ряд данных",
            "Geometric" => "Геометрическое",
            "Open CSV / TXT…" => "Открыть CSV / TXT…",
            "Table" => "Таблица",
            "File exceeds 4 MB" => "Файл больше 4 МБ",
            "Header row" => "Есть заголовок",
            "Column" => "Столбец",
            "Auto" => "Авто",
            "Comma" => "Запятая",
            "Semicolon" => "Точка с запятой",
            "Tab" => "Табуляция",
            "Paste one measurement per line. Repeated values set the frequency." => "Вставьте измерения по одному в строке. Повторы задают частоту.",
            "Grouping" => "Группировка",
            "Recommended" => "Рекомендуемая",
            "No grouping" => "Без группировки",
            "Custom" => "Задать",
            "Showing saved data. Paste or open a series to replace it." => "Показан сохранённый ряд. Для замены вставьте или откройте новые данные.",
            "Value" => "Значение",
            "Std. deviation σ" => "Ст. отклонение σ",
            "Values outside the valid range are resampled." => "Выборки за границами допустимого диапазона отбрасываются.",
            "Assign an operation or configure deliveries, repairs or setup." => "Назначьте операцию оборудованию или настройте поставки, ремонт и переналадку.",
            "Model input" => "Параметр модели",
            "Find equipment or input…" => "Найти станок или параметр…",
            "Once per trial" => "Один раз на испытание",
            "For each delivery" => "Для каждой поставки",
            "For each failure" => "Для каждого отказа",
            "For each transfer" => "Для каждой передачи",
            "For each setup" => "Для каждой переналадки",
            "Each cycle on the selected machine" => "Для каждого цикла на выбранном станке",
            "Distribution" => "Распределение",
            "Estimate from 4,096 draws" => "Оценка по 4 096 выборкам",
            "Median" => "Медиана",
            "Validate the model before configuring inputs." => "Проверьте модель перед настройкой параметров.",
            "Inputs and distributions" => "Параметры и распределения",
            "Apply to model" => "Применить к модели",
            "Input saved to the model. Start a new run." => "Параметр сохранён в модели. Запустите новый расчёт.",
            "Date…" => "Дата…",
            "Pick a date or enter time since the scenario start" => "Выбрать дату или отсчитать время от начала сценария",
            "From scenario start" => "От начала сценария",
            "Mean time between failures" => "Средняя наработка на отказ",
            "Repair duration" => "Длительность ремонта",
            "Set variability under DES → Inputs and distributions." => "Разброс времени настраивается в «Расчёт DES» → «Параметры и распределения».",
            "Shifts define the working week. An empty exception marks a day off." => "Смены задают рабочую неделю. Пустое исключение означает выходной.",
            "Day off" => "Выходной",
            "Special shifts" => "Особые смены",
            "Restore regular schedule" => "Вернуть обычный график",
            "Duration" => "Длительность",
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
            "Migration reads a saved project and does not change the current draft." => {
                "Преобразование читает сохранённый проект и не изменяет текущий черновик."
            }
            "Match legacy route materials" => "Сопоставить материалы старой техкарты",
            "Choose a local material for each ambiguous legacy step. No changes are made until you apply the mapping." => {
                "Выберите локальный материал для каждого неоднозначного шага. До применения сопоставления ничего не изменится."
            }
            "Products on legacy transfers" => "Изделия на старых связях",
            "Choose local material" => "Выберите локальный материал",
            "Apply material mapping" => "Применить сопоставление материалов",
            "This legacy step has several products and cannot map to a single local material." => {
                "На связях этого шага несколько изделий. Шаг нельзя сопоставить с одним локальным материалом."
            }
            "Add a compatible material to this node in the technology system, then return to Routes." => {
                "Добавьте совместимый материал этому узлу в технологической системе, затем вернитесь в «Маршруты»."
            }
            "Processing route migration…" => "Преобразование техкарт…",
            "The migration task stopped unexpectedly." => {
                "Задача преобразования неожиданно завершилась."
            }
            "Preview migration from file…" => "Предпросмотр преобразования файла…",
            "Route migration preview" => "Предпросмотр преобразования техкарт",
            "Save migrated copy…" => "Сохранить преобразованную копию…",
            "Migrated project saved. Open the new file to edit its routes." => {
                "Преобразованный проект сохранён. Откройте новый файл, чтобы редактировать маршруты."
            }
            "Route to keep" => "Сохраняемая техкарта",
            "Routes proposed for removal" => "Предлагается убрать техкарты",
            "Outside this route" => "Вне этого маршрута",
            "Implicit order" => "Неявный заказ",
            "Route steps" => "Шаги маршрута",
            "Route transfers" => "Перемещения маршрута",
            "Output per cycle" => "Выпуск за цикл",
            "References to this route" => "Ссылки на эту техкарту",
            "Edit operation…" => "Редактировать операцию…",
            "Add another visit" => "Добавить повторное посещение",
            "Copy card" => "Копировать карточку",
            "Hidden cards" => "Скрытые карточки",
            "Restore card" => "Восстановить карточку",
            "Remove card" => "Убрать карточку",
            "Hide or delete…" => "Скрыть или удалить…",
            "Remove the last card?" => "Убрать последнюю карточку?",
            "Hide on the diagram" => "Скрыть на схеме",
            "Delete from model…" => "Удалить из модели…",
            "Delete from model" => "Удалить из модели",
            "Delete object from the model?" => "Удалить объект из модели?",
            "Affected transfers" => "Затронутые перемещения",
            "Affected equipment assignments" => "Затронутые назначения оборудования",
            "Affected portfolio orders" => "Затронутые заказы портфеля",
            "Affected accepted orders" => "Затронутые принятые заказы",
            "Affected plan history" => "Затронутая история плана",
            "Plan valid until, ms" => "План действовал до, мс",
            "Affected output plan" => "Затронутый план выпуска",
            "Fixed output plan" => "Фиксированный выпуск",
            "Good units target" => "Целевой годный выпуск",
            "The route is used by a production portfolio or its history. Revise those commitments before deleting the object." => {
                "Маршрут используется в портфеле заказов или его истории. Пересмотрите эти обязательства перед удалением объекта."
            }
            "The route is used by the output plan. Clear the output plan before deleting the object." => {
                "Маршрут используется в плане выпуска. Очистите план выпуска перед удалением объекта."
            }
            "Affected customer orders" => "Затронутые заказы",
            "Interval, ms" => "Интервал, мс",
            "Hiding the card keeps the object, its transfers and the DES calculation unchanged." => {
                "Скрытие карточки не меняет объект, его связи и расчёт DES."
            }
            "Add materials and assign operations in the technology system to populate Routes." => {
                "Добавьте заготовки и изделия и назначьте операции в технологической системе, чтобы заполнить схему."
            }
            "This document contains multiple legacy route maps. Routes cannot be edited until the document is migrated." => {
                "В документе несколько старых техкарт. Редактирование маршрутов возможно только после преобразования документа."
            }
            "Routes could not be synchronized. The draft was not changed." => {
                "Не удалось синхронизировать маршруты. Черновик не изменён."
            }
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
            "Create and assign" => "Создать и назначить",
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
            "Automation diagram" => "Схема автоматизации",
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
            "Route properties" => "Свойства маршрута",
            "Wheel to zoom; drag the background to pan." => {
                "Колесо меняет масштаб, перетаскивание фона перемещает схему."
            }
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
            "Belt acceleration (m/s²)" => "Ускорение ленты (м/с²)",
            "Surface friction coefficient" => "Коэффициент трения поверхности",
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
            "Recent projects" => "Недавние проекты",
            "Remove from recent projects" => "Убрать из недавних проектов",
            "Could not remove from recent projects" => "Не удалось убрать из недавних проектов",
            "Could not open project" => "Не удалось открыть проект",
            "Design and simulate production systems." => {
                "Проектирование и моделирование производственных систем."
            }
            "No preview" => "Нет миниатюры",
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
            "Physical replication workers" => "Потоки физических репликаций",
            "Automatic" => "Автоматически",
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
            "Connect external PLCs" => "Подключить внешние ПЛК",
            "Disconnect external PLCs" => "Отключить внешние ПЛК",
            "External PLCs are unavailable during replay." => {
                "Внешние ПЛК недоступны при воспроизведении."
            }
            "Pause and apply enabled external profiles before connecting." => {
                "Поставьте симуляцию на паузу и примените включённые внешние профили."
            }
            "Only applied profiles are used. Permission is not saved." => {
                "Используются только применённые профили. Разрешение не сохраняется."
            }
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
            "Left drag: move    Ctrl: bypass snap    Right drag: orbit    Shift + left drag: pan    Scroll: zoom" => {
                "ЛКМ: переместить · Ctrl: без привязки · ПКМ: вращение · Shift+ЛКМ: сдвиг · Колесо: масштаб"
            }
            "Right drag: orbit    Shift + left drag: pan    Scroll: zoom" => {
                "ПКМ: вращение    Shift + ЛКМ: сдвиг    Колесо: масштаб"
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
            "Circuit components" => "Состав контуров",
            "Circuit layout" => "Компоновка контуров",
            "Combined FSA" => "Совмещённая ФСА",
            "Circuit structural diagram" => "Структурная схема контура",
            "Structural circuit" => "Контур структурной схемы",
            "Choose circuit" => "Выберите контур",
            "Create a circuit and add its instruments" => {
                "Создайте контур и добавьте в него приборы"
            }
            "Structural circuit unavailable" => "Контур структурной схемы недоступен",
            "Structural circuit has no instruments" => "В контуре структурной схемы нет приборов",
            "Circuit composition and instrument groups" => "Состав контура и группы приборов",
            "Circuit table" => "Таблица контуров",
            "Show circuit table on the sheet" => "Показывать таблицу контуров на листе",
            "Automatic composition sheet" => "Автоматически",
            "Sheet not resolved" => "Лист не найден",
            "Composition sheet" => "Лист состава",
            "No sheet shows this circuit composition" => {
                "Состав контура не показан ни на одном листе"
            }
            "The selected sheet does not show this circuit composition" => {
                "На выбранном листе отсутствует состав контура"
            }
            "Independent FSA" => "Самостоятельная ФСА",
            "Technology basis" => "Технологическая основа",
            "Technology drawing designation" | "Enter the technology drawing designation" => {
                "Обозначение чертежа основы"
            }
            "Process connections drawing" => "Схема соединений ТХ",
            "Engineering system drawing" => "Схема инженерной системы",
            "Create a process flow or piping diagram to use as the basis" => {
                "Для объединения создайте вариант технологической схемы PFD или P&ID"
            }
            "Open technology drawing" => "Открыть технологическую основу",
            "Technology drawing unavailable" => "Технологический чертёж недоступен",
            "External DXF" => "Внешний DXF",
            "Import DXF basis" => "Подключить основу DXF",
            "Replace DXF basis" => "Заменить основу DXF",
            "Remove DXF basis" => "Отключить основу DXF",
            "DXF origin" => "Начало координат DXF",
            "DXF scale" => "Масштаб DXF",
            "Sheet coverage" => "Состав листа",
            "Standard diagram" => "Обычная схема",
            "Whole automation design" => "Все контуры и приборы",
            "Standalone instruments" => "Одиночные приборы",
            "Automatic signal route" => "Автоматическая трасса",
            "Drag the line to insert a bend." => "Потяните линию, чтобы добавить изгиб.",
            "Bend" => "Изгиб",
            "Remove bend" => "Удалить изгиб",
            "Continuation number" => "Номер разрыва",
            "Add local break" => "Добавить разрыв на листе",
            "Extend a signal fragment to make room for a break" => {
                "Удлините фрагмент линии, чтобы поместился разрыв"
            }
            "Extend a signal fragment to show the sheet reference" => {
                "Удлините фрагмент линии, чтобы поместилась межлистовая ссылка"
            }
            "Local signal break" => "Разрыв линии",
            "Remove local break" => "Убрать разрыв",
            "Departure end" => "Конец первого фрагмента",
            "Arrival end" => "Начало второго фрагмента",
            "Bends before break" => "Изгибов до разрыва",
            "Separate break ends and clear instrument symbols" => {
                "Разнесите концы разрыва и вынесите их за пределы УГО приборов"
            }
            "Open linked sheet" => "Открыть связанный лист",
            "Remove continuation" => "Удалить ссылку",
            "Add continuation" => "Добавить разрыв и ссылку",
            "Off-sheet connection" => "Связь за пределами листа",
            "Working limits" => "Рабочие пределы",
            "Signal line for working limits" => "Линия связи для рабочих пределов",
            "Working minimum" => "Рабочий минимум",
            "Circuit index" => "Таблица контуров",
            "Sheet review" => "Проверка листа",
            "Publish FSA sheets" => "Выпуск листов ФСА",
            "Automation working package" => "Рабочий комплект автоматизации",
            "General working data" => "Общие данные по рабочим чертежам",
            "Automation diagram (FSA)" => "Схема автоматизации (ФСА)",
            "Electrical or pneumatic schematic" => {
                "Принципиальная электрическая или пневматическая схема"
            }
            "External wiring diagram" => "Схема внешних проводок",
            "External wiring table" => "Таблица внешних проводок",
            "Equipment and wiring layout" => "Чертёж расположения оборудования и проводок",
            "Installation drawing" => "Чертёж установки средств автоматизации",
            "Create editable installation drawing" => "Создать редактируемый чертёж установки",
            "Editable installation drawing" => "Редактируемый чертёж установки",
            "Apply installation drawing" => "Применить чертёж установки",
            "Export installation PDF" => "Выпустить чертёж установки в PDF",
            "Installation sheet and support" => "Лист и несущая конструкция",
            "Installation specification · Form 7" => "Спецификация к чертежу установки · форма 7",
            "Installation inscriptions · Form 9" => "Таблица надписей · форма 9",
            "Installation front view" => "Чертёж установки · вид спереди",
            "Installation top view" => "Вид сверху",
            "Installation left view" => "Вид слева",
            "Installation right view" => "Вид справа",
            "Additional installation views" => "Дополнительные виды",
            "Embedded sleeve sketch" => "Эскиз закладной плиты с гильзой",
            "Embedded sleeve variants" => "Исполнения закладной плиты с гильзой",
            "Add sleeve variant" => "Добавить исполнение",
            "Remove sleeve variant" => "Удалить исполнение",
            "Shared item code" => "Общая часть кода изделия",
            "Installation variant" => "Исполнение",
            "Clear installation variant" => "Снять выбор исполнения",
            "FSA positions for this variant" => "Позиции ФСА для этого исполнения",
            "Link the FSA positions on this document first" => "Сначала свяжите позиции ФСА в карточке документа",
            "Remove unavailable FSA position" => "Убрать недоступную позицию ФСА",
            "Change hole sizes for this variant" => "Задать размеры отверстий для этого исполнения",
            "Use base hole pattern" => "Использовать отверстия основного исполнения",
            "Variant table · dimensions in mm" => "Таблица исполнений · размеры в мм",
            "Variant table starts on sheet 2" => "Таблица исполнений начинается на листе 2",
            "Estimated mass is given in the variant table" => "Ориентировочная масса приведена в таблице исполнений",
            "Check the execution dimensions, mass, code and FSA positions" => "Проверьте размеры, массу, коды и позиции ФСА исполнений",
            "Check the dimensions and hole pattern for this variant" => "Проверьте размеры и отверстия исполнения",
            "Enter the estimated mass for this variant" => "Укажите ориентировочную массу исполнения",
            "Enter a distinct code for this variant" => "Укажите отдельный код исполнения",
            "Link the FSA position on the current sketch revision" => "Свяжите позицию ФСА с текущей редакцией эскиза",
            "Select a current installation variant from the grouped sketch" => "Выберите действующее исполнение на групповом эскизе",
            "The selected variant does not include the installation instrument position" => {
                "Позиция прибора не входит в выбранное исполнение"
            }
            "Single cabinet drawing" => "Чертёж общего вида одиночного шкафа",
            "Compound cabinet drawing" => "Чертёж общего вида составного щита",
            "Cabinet albums" => "Альбомы чертежей щитов",
            "Cabinet album" => "Альбом чертежей щитов",
            "Cabinet drawing" => "Чертёж общего вида щита",
            "Add cabinet album" => "Создать альбом щитов",
            "Apply cabinet album" => "Применить изменения альбома",
            "Export cabinet album ZIP" => "Выпустить альбом в ZIP",
            "Save draft album ZIP" => "Сохранить черновой альбом в ZIP",
            "Cabinet album saved" => "Альбом сохранён",
            "Cabinet album ready for release" => "Альбом готов к выпуску",
            "Cabinet album requires changes" => "Исправьте альбом чертежей щитов",
            "Cabinet album documents" => "Документы альбома щитов",
            "Cabinet album document" => "Документ для альбома щитов",
            "Add album document" => "Добавить в альбом",
            "Cabinet album contents" => "Содержание альбома чертежей щитов",
            "Sketch issue" => "Выпуск эскизов нетиповых изделий",
            "Electronic originals" => "Электронные подлинники",
            "Export originals archive" => "Выгрузить архив подлинников",
            "Register original" => "Зарегистрировать подлинник",
            "Current originals" => "Действующие подлинники",
            "Retired originals" => "Заменённые и аннулированные подлинники",
            "Current original" => "Действующий подлинник",
            "Superseded original" => "Заменённый подлинник",
            "Cancelled original" => "Аннулированный подлинник",
            "Replacement revision" => "Редакция взамен",
            "Save original file" => "Сохранить файл подлинника",
            "Select working edition" => "Выбрать документ и редакцию",
            "Original already registered" => "Подлинник уже зарегистрирован",
            "Registration date" => "Дата регистрации",
            "Accepted by" => "Принял на хранение",
            "Equivalent A1 sheets" => "Листов в пересчёте на А1",
            "Add original file" => "Добавить файл подлинника",
            "Use attached document file" => "Взять приложенный файл документа",
            "Remove original file" => "Убрать файл",
            "Accept original into archive" => "Принять подлинник на хранение",
            "Cancel registered original" => "Аннулировать подлинник",
            "Change date" => "Дата изменения",
            "Confirm cancellation and withdraw document" => "Подтвердить аннулирование и исключить документ из комплекта",
            "Confirm original cancellation" => "Подтвердить аннулирование подлинника",
            "Original archive saved" => "Архив подлинников сохранён",
            "Original status" => "Состояние подлинника",
            "PDF pages" => "Страниц в PDF",
            "Paper document stamps" => "Штампы для бумажных документов",
            "Sheet replacement and cancellation" => "Замена и аннулирование листов",
            "Cancelled whole original" => "Аннулирование всего подлинника",
            "Archive copy of paper original" => "Архивная копия бумажного подлинника",
            "Select document change" => "Выбрать изменение документа",
            "Select working document" => "Выбрать рабочий документ",
            "Select document revision" => "Выбрать редакцию документа",
            "Original edition" => "Редакция подлинника",
            "Old paper sheet numbers if unrecorded" => "Номера листов прежнего подлинника, если они не сохранены",
            "External authorization registration date" => "Дата регистрации внешнего разрешения (ГГГГ-ММ-ДД)",
            "Archive reason" => "Причина архивирования",
            "Affected paper sheets" => "Листов для нанесения штампов",
            "Save paper stamps PDF" => "Сохранить штампы в PDF",
            "Paper stamps saved" => "Штампы сохранены",
            "Paper stamps preview" => "Предпросмотр штампов",
            "Print at actual size" => "Печать в масштабе 100 %",
            "General arrangement sketches for nonstandard products" => "Эскизные чертежи общих видов нетиповых изделий",
            "Document stage" => "Вид док.",
            "Working documentation" => "Рабочая документация",
            "Title page" => "Титульный лист",
            "Sketch issue contents" => "Содержание выпуска",
            "Total issue sheets" => "Всего листов в выпуске",
            "Create sketch issue" => "Создать выпуск эскизов",
            "Apply sketch issue" => "Применить выпуск эскизов",
            "Remove sketch issue" => "Удалить выпуск эскизов",
            "Remove sketch from issue" => "Убрать из выпуска",
            "Add sketch to issue" => "Добавить эскиз в выпуск",
            "Sketch issue requires changes" => "Выпуск эскизов требует исправлений",
            "Complete the sketch issue title page" => "Заполните титульный лист выпуска эскизов",
            "Select sketches for the issue" => "Выберите эскизы для выпуска",
            "Sketch issue source is missing" => "Чертёж эскиза отсутствует",
            "Select an editable sketch or attached PDF" => "Выберите редактируемый эскиз или приложенный PDF",
            "Sketch designation must use the issue prefix and a number" => "Обозначение эскиза должно содержать обозначение выпуска и порядковый номер",
            "Sketch issue source revision changed" => "Редакция эскиза изменилась",
            "Sketch issue source requires changes" => "Эскиз требует исправлений",
            "Confirm forms 5 and 6 for the current attached PDF" => "Подтвердите формы 5 и 6 для текущего приложенного PDF",
            "Confirm sketch forms 5 and 6" => "Подтвердить надписи форм 5 и 6",
            "Save attached sketch PDF" => "Сохранить приложенный эскиз PDF",
            "Export sketch issue ZIP" => "Выпустить эскизы в ZIP",
            "Save draft sketch issue ZIP" => "Сохранить черновик выпуска эскизов",
            "Sketch issue saved" => "Выпуск эскизов сохранён",
            "Preview sketch issue title and contents" => "Предпросмотр титульного листа и содержания",
            "Cabinet album contents preview" => "Предпросмотр содержания альбома",
            "Duplicate cabinet album" => "Дублировать альбом щитов",
            "Remove cabinet album" => "Удалить альбом щитов",
            "Cabinet manufacturer" => "Изготовитель щитов",
            "Manufacturing documentation requirements" => {
                "Требования к документации для изготовления"
            }
            "Included by reference" => "Включён по ссылке",
            "Use current revision" => "Принять текущую редакцию",
            "Complete the cabinet album details" => "Заполните реквизиты альбома щитов",
            "Select at least one cabinet drawing for the album" => {
                "Выберите хотя бы один чертёж щита для альбома"
            }
            "Cabinet album document is missing" => "Документ альбома отсутствует",
            "Select a cabinet drawing or wiring table" => {
                "Выберите чертёж щита или таблицу проводок"
            }
            "Cabinet album revision has changed" => "Редакция документа альбома изменилась",
            "Cabinet album source revisions disagree" => {
                "Редакции связанных документов альбома расходятся"
            }
            "Cabinet album source requires changes" => "Исправьте исходный документ альбома",
            "Add note" => "Добавить примечание",
            "Source document" => "Исходный документ",
            "No." => "№",
            "Unfolded" => "Развернуто",
            "Schematic plan of compound cabinet" => "Схематичный план составного щита",
            "Assembly units" => "Сборочные единицы",
            "Cabinet sections in front view order" => "Секции в порядке на виде спереди",
            "Add cabinet section" => "Добавить секцию",
            "Single cabinet source drawing" => "Чертёж одиночного шкафа",
            "Additional undrawn units" => "Количество единиц без изображения",
            "Front left corner on plan (mm)" => "Левый передний угол на плане (мм)",
            "Clockwise front angle (degrees)" => "Поворот фасада по часовой стрелке (°)",
            "Place at least two sections in the compound cabinet" => {
                "Разместите не менее двух секций составного щита"
            }
            "Select a specification position and complete the section dimensions" => {
                "Выберите позицию спецификации и укажите размеры секции"
            }
            "Separate overlapping cabinet sections in the plan" => {
                "Устраните пересечение секций щита на плане"
            }
            "Select a current single cabinet drawing for the assembly unit" => {
                "Выберите действующий чертёж одиночного шкафа для сборочной единицы"
            }
            "Arrange the straight cabinet from left to right" => {
                "Упорядочите секции прямого щита слева направо"
            }
            "Apply cabinet drawing to update the preview" => {
                "Примените чертёж шкафа для обновления предпросмотра"
            }
            "Sheet ready for release" => "Лист готов к выпуску",
            "Apply cabinet drawing" => "Применить чертёж шкафа",
            "Export cabinet PDF" => "Выпустить чертёж шкафа в PDF",
            "Duplicate cabinet drawing" => "Дублировать чертёж шкафа",
            "Remove cabinet drawing" => "Удалить редактируемый чертёж шкафа",
            "Cabinet drawing preview" => "Предпросмотр чертежа шкафа",
            "Cabinet drawing requires changes" => "Исправьте чертёж шкафа",
            "Cabinet width, height and depth (mm)" => "Ширина, высота и глубина шкафа (мм)",
            "Cabinet construction" => "Щитовая конструкция",
            "Cabinet front view" => "Вид спереди",
            "Cabinet roof with entries" => "Вид на крышку шкафа с вводами",
            "Unfolded cabinet interior" => "Вид на внутренние плоскости (развёрнуто)",
            "Left sidewall" => "Левая боковая стенка",
            "Rear panel" => "Задняя панель",
            "Right sidewall" => "Правая боковая стенка",
            "Inner door face" => "Внутренняя сторона двери",
            "Cabinet face" => "Плоскость шкафа",
            "Additional cabinet planes" => "Дополнительные внутренние плоскости",
            "Add cabinet plane" => "Добавить плоскость",
            "Cabinet plane name" => "Наименование плоскости",
            "Custom plane outline" => "Контур по вершинам",
            "Add outline vertex" => "Добавить вершину контура",
            "Cabinet fragments" => "Фрагменты видов шкафа",
            "Add cabinet fragment" => "Добавить фрагмент вида",
            "Cabinet fragment" => "Фрагмент",
            "Cabinet fragment name" => "Наименование фрагмента",
            "Fragment upper left corner (mm)" => "Верхний левый угол фрагмента (мм)",
            "Fragment size (mm)" => "Размер фрагмента (мм)",
            "Cabinet view" => "Вид шкафа",
            "Complete the cabinet plane and correct its outline" => {
                "Заполните параметры плоскости и исправьте её контур"
            }
            "Place the cabinet fragment within its source view" => {
                "Разместите фрагмент в пределах исходного вида"
            }
            "Choose a format or scale that fits the cabinet fragment" => {
                "Подберите формат и масштаб для фрагмента вида"
            }
            "Cabinet specification · Form 7" => "Спецификация шкафа · форма 7",
            "Cabinet inscriptions · Form 9" => "Надписи шкафа · форма 9",
            "Cabinet equipment and mounting" => "Аппаратура и крепления",
            "Cabinet bundles and mimic lines" => "Жгуты и линии мнемосхемы",
            "Add cabinet placement" => "Добавить размещение",
            "Add cabinet route" => "Добавить трассу",
            "Add cabinet specification item" => "Добавить строку спецификации",
            "Add roof entry" => "Добавить ввод на крышке",
            "Add inscription" => "Добавить надпись",
            "Add bend point" => "Добавить точку изгиба",
            "Cabinet wiring table" => "Таблица соединений или подключения шкафа",
            "Specification section" => "Раздел спецификации",
            "Cabinet documentation" => "Документация",
            "Cabinet parts" => "Детали",
            "Standard products" => "Стандартные изделия",
            "Other cabinet products" => "Прочие изделия",
            "Cabinet instruments" => "Приборы",
            "Electrical apparatus" => "Электроаппараты",
            "Piping valves" => "Трубопроводная арматура",
            "Electrical installation products" => "Изделия для электромонтажа",
            "Tubing installation products" => "Изделия для монтажа трубных проводок",
            "Inscription products" => "Изделия для нанесения надписей",
            "Materials" => "Материалы",
            "Centre on face (mm)" => "Центр на плоскости (мм)",
            "Centre on roof (mm)" => "Центр на крышке (мм)",
            "Coordinates (mm)" => "Координаты (мм)",
            "Diameter (mm)" => "Диаметр (мм)",
            "Outline" => "Контур",
            "Ellipse" => "Эллипс",
            "Caption" => "Подпись",
            "Mark" => "Маркировка",
            "Position" => "Позиция",
            "Route type" => "Тип трассы",
            "Electric bundle" => "Жгут электропроводки",
            "Tubing bundle" => "Жгут трубной проводки",
            "Mimic line" => "Линия мнемосхемы",
            "Complete the cabinet drawing title block" => {
                "Заполните основные реквизиты чертежа шкафа"
            }
            "Enter positive cabinet width, height and depth" => {
                "Введите ненулевые ширину, высоту и глубину шкафа"
            }
            "Select the cabinet construction from standard products" => {
                "Выберите щитовую конструкцию из стандартных изделий"
            }
            "Complete the cabinet specification item" => "Заполните позицию спецификации шкафа",
            "Duplicate cabinet specification position" => {
                "Повторяющаяся позиция спецификации шкафа"
            }
            "Select a current cabinet wiring table for the documentation row" => {
                "Выберите действующую таблицу соединений или подключения для строки документации"
            }
            "Place the item within the cabinet face and select its specification position" => {
                "Разместите изделие в пределах плоскости и выберите позицию спецификации"
            }
            "Check the instrument position against the FSA" => "Сверьте позицию прибора с ФСА",
            "Place an identified cable or tube entry within the cabinet roof" => {
                "Разместите и обозначьте ввод в пределах крышки шкафа"
            }
            "Separate the overlapping cabinet roof entries" => {
                "Разведите пересекающиеся вводы на крышке шкафа"
            }
            "Complete the bundle or mimic line within its cabinet face" => {
                "Проложите жгут или линию мнемосхемы в пределах нужной плоскости"
            }
            "Complete the cabinet inscription and place it on the front" => {
                "Заполните надпись и разместите её на передней плоскости"
            }
            "The cabinet table row does not fit on the sheet" => {
                "Строка таблицы шкафа не помещается на листе"
            }
            "Choose a larger format or smaller scale for the cabinet view" => {
                "Выберите больший формат или уменьшите масштаб вида шкафа"
            }
            "Apply embedded sleeve sketch" => "Применить эскиз закладной конструкции",
            "Export embedded sleeve PDF" => "Выпустить эскиз в PDF",
            "Duplicate embedded sleeve sketch" => "Дублировать эскиз",
            "Remove embedded sleeve sketch" => "Удалить редактируемый эскиз",
            "Embedded sleeve preview" => "Предпросмотр эскиза",
            "Embedded sleeve sketch requires changes" => "Исправьте эскиз закладной конструкции",
            "Sketch item code" => "Код нетипового изделия",
            "Embedded plate" => "Закладная плита",
            "Embedded sleeve" => "Гильза",
            "Embedded sleeve front view" => "Вид спереди",
            "Section A–A" => "Разрез А–А",
            "Plate width (mm)" => "Ширина плиты (мм)",
            "Plate height (mm)" => "Высота плиты (мм)",
            "Plate thickness (mm)" => "Толщина плиты (мм)",
            "Plate material" => "Материал плиты",
            "Sleeve material" => "Материал гильзы",
            "Outer diameter (mm)" => "Наружный диаметр (мм)",
            "Bore diameter (mm)" => "Диаметр прохода (мм)",
            "Sleeve projection (mm)" => "Вылет гильзы (мм)",
            "Four bolt holes" => "Четыре крепёжных отверстия",
            "Horizontal pitch (mm)" => "Горизонтальный шаг (мм)",
            "Vertical pitch (mm)" => "Вертикальный шаг (мм)",
            "Bolt hole diameter (mm)" => "Диаметр крепёжного отверстия (мм)",
            "Complete the embedded sleeve sketch title and item code" => {
                "Заполните основные реквизиты эскиза и код изделия"
            }
            "Use the package designation followed by .Н and a positive sketch number" => {
                "Добавьте к обозначению комплекта .Н и порядковый номер эскиза"
            }
            "Enter positive plate dimensions and thickness" => {
                "Введите ненулевые габариты и толщину плиты"
            }
            "Enter the sleeve projection and diameters within the plate" => {
                "Задайте вылет и диаметры гильзы в пределах плиты"
            }
            "Keep the bolt holes inside the plate and clear of the sleeve and each other" => {
                "Разместите отверстия внутри плиты без пересечения с гильзой и друг с другом"
            }
            "Enter the plate and sleeve materials" => "Укажите материалы плиты и гильзы",
            "Enter the estimated mass of the embedded assembly" => {
                "Укажите ориентировочную массу закладной конструкции"
            }
            "Estimated assembly mass (kg)" => "Ориентировочная масса изделия (кг)",
            "Sketch specification · Form 7" => "Спецификация · форма 7",
            "Enter the technical requirements for the embedded sleeve" => {
                "Внесите технические требования к закладной конструкции"
            }
            "Choose a larger sheet or smaller scale for the sketch and requirements" => {
                "Выберите больший формат или уменьшите масштаб эскиза"
            }
            "Organization" => "Организация",
            "Sheet format" => "Формат листа",
            "Installation assignments" => "Монтажные задания смежным дисциплинам",
            "Installation assignment" => "Монтажное задание смежной дисциплине",
            "Add installation assignment" => "Добавить монтажное задание",
            "Apply installation assignment" => "Применить монтажное задание",
            "Confirm installation assignment" => "Подтвердить монтажное задание",
            "Duplicate installation assignment" => "Дублировать монтажное задание",
            "Remove installation assignment" => "Удалить монтажное задание",
            "Installation assignment requires changes" => "Исправьте монтажное задание",
            "Export installation assignment" => "Выпустить монтажное задание в ZIP",
            "Save draft assignment" => "Сохранить черновик задания",
            "Installation assignment saved" => "Монтажное задание сохранено",
            "Installation drawing issued by another discipline" => {
                "Ссылочный чертёж установки смежной марки"
            }
            "Assignment preview" => "Предпросмотр задания",
            "Installation assignment checked by" => "Проверил",
            "Assignment designation" => "Обозначение задания",
            "Receiving organization" => "Организация-получатель",
            "Receiving discipline" => "Марка смежного комплекта",
            "Installation site on equipment or piping" => {
                "Место установки на оборудовании или трубопроводе"
            }
            "Drawing coordinate system and datum" => "Система координат и база отсчёта",
            "Installation point X, Y, Z (mm)" => "Точка установки X, Y, Z (мм)",
            "Drawing issue purpose" => "Основание для включения чертежа",
            "Transfer to the other discipline only" => "Только передача смежной дисциплине",
            "Automation wiring is connected here" => "Подключение внешней проводки автоматизации",
            "Primary instrument is installed after equipment assembly" => {
                "Первичный прибор устанавливается после монтажа оборудования"
            }
            "No external wiring connections" => "Подключения внешней проводки отсутствуют",
            "Add connection axis" => "Добавить ось подключения",
            "Remove connection axis" => "Удалить ось подключения",
            "Connection axis" => "Ось подключения",
            "Connection point X, Y, Z (mm)" => "Точка подключения X, Y, Z (мм)",
            "Wiring direction ΔX, ΔY, ΔZ" => "Направление проводки ΔX, ΔY, ΔZ",
            "Select a current FSA instrument position" => {
                "Выберите действующую позицию прибора на ФСА"
            }
            "Enter the installation point in the drawing coordinate system" => {
                "Задайте точку установки в системе координат чертежа"
            }
            "Enter the connection coordinates and a nonzero axis direction" => {
                "Задайте координаты подключения и ненулевое направление оси"
            }
            "Select the current sheet of an attached installation or embedded structure drawing" => {
                "Выберите лист действующего чертежа установки или закладной конструкции"
            }
            "Match the drawing issue status to the installation purpose" => {
                "Укажите принадлежность чертежа к комплекту по назначению задания"
            }
            "Use a unique installation assignment designation" => {
                "Задайте уникальное обозначение монтажного задания"
            }
            "Confirm the current drawing and instrument position" => {
                "Подтвердите действующий чертёж и позицию прибора"
            }
            "Support thickness (mm)" => "Толщина опоры (мм)",
            "Make room for the installation position label" => {
                "Освободите место для номера позиции на чертеже установки"
            }
            "Component depth (mm)" => "Глубина детали (мм)",
            "Stand-off from support (mm)" => "Отступ от поверхности опоры (мм)",
            "Enter the support thickness for additional views" => {
                "Задайте толщину опоры для дополнительных видов"
            }
            "Enter the component depth for additional views" => {
                "Задайте глубину детали для дополнительных видов"
            }
            "Installation · sheet 1" => "Чертёж установки · лист 1",
            "Add installation item" => "Добавить позицию спецификации",
            "Support specification item" => "Позиция несущей конструкции",
            "Installation specification item" => "Позиция спецификации установки",
            "Mounted components" => "Установленные приборы и детали",
            "Add mounted component" => "Добавить прибор или деталь",
            "Place on installation preview" => "Указать центр на чертеже",
            "External wiring on installation" => "Внешние проводки на чертеже установки",
            "Add installation connection" => "Добавить подключение проводки",
            "Mounted connection target" => "К какому прибору подключить",
            "Select wiring connection" => "Выберите проводку и её конец",
            "External endpoint (mm)" => "Внешний конец проводки (мм)",
            "Wiring bend (mm)" => "Изгиб проводки (мм)",
            "Add wiring bend" => "Добавить изгиб проводки",
            "Installation axis dimensions" => "Межосевые размеры установки",
            "Add installation axis dimension" => "Добавить межосевой размер",
            "Add installation inscription" => "Добавить табличку с надписью",
            "Inscription no." => "Номер надписи",
            "Inscription text" => "Текст надписи",
            "Installation preview" => "Предпросмотр чертежа установки",
            "Duplicate installation drawing" => "Дублировать чертёж установки",
            "Remove editable installation drawing" => "Удалить редактируемый чертёж установки",
            "Support width and height (mm)" => "Ширина и высота конструкции (мм)",
            "Center on support (mm)" => "Координаты центра на конструкции (мм)",
            "Outline size (mm)" => "Ширина и высота контура (мм)",
            "Position on installation" => "Позиционное обозначение на чертеже",
            "Rectangular outline" => "Прямоугольный контур",
            "Elliptical outline" => "Эллиптический контур",
            "Requires external wiring" => "Требуется подключение внешней проводки",
            "Automation equipment" => "Технические средства автоматизации",
            "Supports and mounting hardware" => "Изделия для установки и крепления",
            "Wiring installation components" => "Изделия и детали для монтажа проводок",
            "Cables, wires and tubes" => "Кабели, провода и трубы",
            "Complete installation title block" => "Заполните основную надпись чертежа установки",
            "Enter support dimensions and select its specification item" => {
                "Укажите размеры конструкции и её позицию в спецификации"
            }
            "Add mounted equipment or wiring supports" => {
                "Добавьте установленные приборы или крепления проводок"
            }
            "Complete the installation specification item" => {
                "Заполните позицию спецификации установки"
            }
            "Duplicate installation position" => "Повторяющаяся позиция на чертеже установки",
            "Place the component within the support and enter its size" => {
                "Разместите деталь в пределах конструкции и задайте её размеры"
            }
            "Select an installation specification item for the component" => {
                "Выберите для детали позицию спецификации установки"
            }
            "Check the current FSA position of the mounted instrument" => {
                "Сверьте позицию установленного прибора с ФСА"
            }
            "Add the required external wiring connection" => {
                "Добавьте требуемое подключение внешней проводки"
            }
            "Select a current wiring table end that matches the instrument" => {
                "Выберите конец проводки данного прибора из действующей таблицы"
            }
            "Route the external wiring away from its connection side" => {
                "Выведите проводку наружу со стороны подключения"
            }
            "The referenced installation wiring table is incomplete" => {
                "Связанная таблица проводок требует исправлений"
            }
            "Select two component axes with a nonzero distance in this direction" => {
                "Выберите две оси деталей с ненулевым расстоянием в этом направлении"
            }
            "Complete the plate inscription, number, quantity and outline" => {
                "Укажите текст, номер, количество и размеры таблички"
            }
            "The installation table row does not fit on the sheet" => {
                "Строка таблицы чертежа установки не помещается на листе"
            }
            "Move the installation geometry or label inside the drawing area" => {
                "Переместите изображение или надпись в рабочую область чертежа"
            }
            "Installation requires changes" => "Чертёж установки требует исправлений",
            "Drawing saved" => "Чертёж сохранён",
            "Equipment and materials specification" => "Спецификация оборудования и материалов",
            "Nonstandard equipment drawings" => "Чертежи нетипового оборудования",
            "Equipment data sheet" => "Опросный лист",
            "Order card" => "Карта заказа",
            "Other supporting document" => "Другой прилагаемый документ",
            "Document revision" => "Редакция документа",
            "Document type" => "Тип документа",
            "Document file" => "Файл документа",
            "Required documents" => "Состав по техническому заданию",
            "Package designation" => "Обозначение комплекта",
            "Project brief reference" => "Техническое задание",
            "Apply required documents" => "Применить состав комплекта",
            "Circuit coverage in working documents" => "Состав контуров в рабочих документах",
            "Add circuit coverage requirement" => "Добавить требование к составу контура",
            "Apply circuit coverage requirement" => "Применить требование",
            "Remove circuit coverage requirement" => "Удалить требование",
            "Devices outside this document's scope" => "Приборы вне состава этого вида документа",
            "Reason for exception" => "Причина исключения",
            "Coverage circuit unavailable" => "Контур из требования недоступен",
            "Coverage requires an applicable position" => {
                "Укажите хотя бы одну применимую позицию контура"
            }
            "Remove the exception for a device outside this circuit" => {
                "Удалите исключение для прибора вне контура"
            }
            "No verified position in the current documents" => {
                "Нет подтверждённой позиции в действующих редакциях"
            }
            "External wiring connections" => "Соединения внешних проводок",
            "Add wiring requirement" => "Добавить проверку соединения",
            "Apply wiring requirement" => "Применить проверку соединения",
            "Remove wiring requirement" => "Удалить проверку соединения",
            "Connection ID" => "Идентификатор соединения",
            "FSA signal" => "Сигнал ФСА",
            "A wiring requirement already uses this ID" => {
                "Проверка с этим идентификатором уже существует"
            }
            "From terminal or port" => "Исходная клемма или порт",
            "To terminal or port" => "Конечная клемма или порт",
            "Attach wiring CSV" => "Подключить CSV проводок",
            "Remove wiring CSV" => "Отключить CSV проводок",
            "Wiring index needs updating" => "Обновите CSV проводок для этой редакции",
            "Wiring check pending" => "Требуется проверка трассы",
            "Wiring path verified" => "Трасса подтверждена",
            "Wiring branches verified" => "Разветвлённое соединение подтверждено",
            "Additional wiring target" => "Дополнительная точка подключения",
            "Terminal or port" => "Клемма или порт",
            "Add wiring target" => "Добавить точку подключения",
            "Remove wiring target" => "Удалить точку подключения",
            "Forms 7 and 8" => "Формы 7 и 8",
            "Create editable wiring table" => "Создать редактируемую таблицу",
            "Apply wiring table" => "Применить таблицу",
            "Export wiring tables PDF" => "Выпустить таблицы в PDF",
            "Save draft wiring tables" => "Сохранить черновик таблиц",
            "Wiring tables saved" => "Таблицы проводок сохранены",
            "Wiring table requires changes" => "Таблицу проводок нужно дополнить",
            "Wiring table checks" => "Проверки таблицы проводок",
            "FSA device" => "Прибор на ФСА",
            "No FSA device" => "Без привязки к ФСА",
            "No wiring check" => "Без проверки трассы",
            "Wiring run" => "Проводка",
            "Form" => "Форма",
            "Linked FSA device is unavailable" => "Связанный прибор недоступен на ФСА",
            "FSA position changed. Select the device again to use the current position" => {
                "Позиция ФСА изменилась. Повторно выберите прибор"
            }
            "Wiring check no longer exists" => "Проверка трассы удалена",
            "Wiring check requires a different document type" => {
                "Проверка трассы задана для другого вида документа"
            }
            "Wiring medium differs from the FSA signal" => {
                "Вид проводки отличается от вида сигнала ФСА"
            }
            "Link the equipment position to the FSA device" => {
                "Привяжите позицию оборудования к прибору на ФСА"
            }
            "The conductor starts and ends at the same contact" => {
                "Проводник начинается и заканчивается на одном контакте"
            }
            "The wiring check failed. Review the contacts in Package checks" => {
                "Трасса не подтверждена. Сверьте контакты в проверке комплектности"
            }
            "Working automation documentation" => "Рабочая документация автоматизации",
            "Form 1 · Restriction devices" => {
                "Форма 1 · Исходные данные и результаты расчётов сужающих устройств"
            }
            "Form 2 · Control elements" => {
                "Форма 2 · Исходные данные и результаты расчётов регулирующих органов"
            }
            "Form 3 · Embedded fittings and primary instruments" => {
                "Форма 3 · Перечень закладных конструкций и первичных приборов"
            }
            "Form 4 · Embedded structures, devices and facilities" => {
                "Форма 4 · Перечень закладных конструкций, устройств и сооружений"
            }
            "Equipment specification position" => "Поз. обозначение по спецификации оборудования",
            "Installation location" => "Место установки",
            "Internal diameter at 20 °C, mm" => "Внутренний диаметр при 20 °C, мм",
            "Material name and grade" => "Наименование и марка материала",
            "Measured flow" => "Измеряемый расход",
            "Measurement unit" => "Единица измерения",
            "Minimum" => "Минимум",
            "Maximum" => "Максимум",
            "Measured medium" => "Параметры измеряемой среды",
            "Absolute pressure" => "Абсолютное давление",
            "Temperature, °C" => "Температура, °C",
            "Density at operating conditions" => "Плотность в рабочих условиях",
            "Relative humidity, % or compressibility factor" => {
                "Относительная влажность, % или коэффициент сжимаемости"
            }
            "Differential pressure meter" => "Дифманометр",
            "Type and model" => "Тип, модель",
            "Calculated differential pressure" => "Расчётный перепад давления",
            "Range unit" => "Единица измерения пределов",
            "Measuring range" => "Пределы измерения",
            "Restriction device" => "Сужающее устройство",
            "Name, kind or type" => "Наименование, вид или тип",
            "Calculated orifice bore, mm" => "Расчётный диаметр прохода, мм",
            "General arrangement drawing designation" => "Обозначение чертежа общего вида",
            "Pressure loss" => "Потеря давления",
            "Controlled medium" => "Параметры регулируемой среды",
            "Name of the medium" => "Наименование среды",
            "Absolute pressure upstream" => "Абсолютное давление перед дросселирующим органом",
            "Absolute pressure downstream" => "Абсолютное давление после дросселирующего органа",
            "Operating density upstream" => "Плотность перед органом в рабочих условиях",
            "Compressibility factor" => "Коэффициент сжимаемости",
            "Flow rate" => "Расход",
            "Pipeline diameter, mm" => "Диаметр трубопровода, мм",
            "Control element" => "Регулирующий орган",
            "Type" => "Тип",
            "Calculated Kv" => "Kv по расчёту",
            "Catalog Kv" => "Kv по каталогу",
            "Nominal diameter DN, mm" => "Условный проход DN, мм",
            "Automation working drawings" => "Рабочие чертежи автоматизации",
            "Measured or controlled parameter of the medium" => {
                "Измеряемый или регулируемый параметр среды"
            }
            "Instrument name and type" => "Наименование и тип прибора",
            "Other disciplines' working drawings" => {
                "Рабочие чертежи технологических и смежных марок"
            }
            "Installation location and instrument assembly requirements" => {
                "Место установки и требования к размещению прибора"
            }
            "Embedded fitting or connecting device" => {
                "Закладная конструкция или присоединительное устройство"
            }
            "Installation drawing designation" => "Обозначение чертежа установки",
            "Installation flow diagram or combined automation drawing designation" => {
                "Обозначение монтажно-технологической или принципиально-технологической схемы автоматизации"
            }
            "Position in the technology equipment specification" => {
                "Номер позиции по спецификации технологического оборудования"
            }
            "Number of points" => "Число точек",
            "Embedded structure, device or facility" => {
                "Наименование закладной конструкции, устройства, сооружения"
            }
            "Location of the structure, device or facility" => {
                "Место размещения конструкции, устройства, сооружения"
            }
            "Working drawing discipline mark" => "Марка рабочей документации",
            "Additional forms under clause 5.2.2" => "Дополнительные формы по п. 5.2.2",
            "Record form applicability" => "Указать применимость форм",
            "Applicability pending" => "Применимость не определена",
            "Required for this package" => "Требуется в комплекте",
            "Not applicable to this package" => "Не применяется в комплекте",
            "Supplied with the equipment" => "Входит в комплект поставки оборудования",
            "Basis for omitting this form" => "Основание для исключения формы",
            "Data source or calculation reference" => "Источник данных или обозначение расчёта",
            "Select an FSA position" => "Выберите позицию ФСА",
            "Duplicate row" => "Дублировать строку",
            "Add form row" => "Добавить строку формы",
            "Specify form applicability" => "Укажите применимость формы",
            "Enter the basis for omitting this form" => "Укажите основание для исключения формы",
            "Add at least one form row" => "Добавьте хотя бы одну строку формы",
            "Enter a value" => "Укажите значение",
            "The linked FSA position is missing" => "Связанная позиция ФСА отсутствует",
            "General data and registers" => "Общие данные и ведомости",
            "Document change history" => "Учёт изменений документа",
            "Repl." => "Зам.",
            "Add." => "Нов.",
            "Canc." => "Аннул.",
            "Working drawings register continued" => "Ведомость рабочих чертежей (продолжение)",
            "Register continues on sheet" => "Продолжение ведомости см. на листе",
            "Add working drawings register continuations" => "Добавьте листы продолжения ведомости",
            "The numbered register requires general data" => {
                "Для ведомости с присвоенными номерами нужны общие данные"
            }
            "PDF page" => "Страница PDF",
            "Wiring drawing references" => "Ссылки на чертежи проводки",
            "References on the wiring diagram" => "Ссылки на схеме внешних проводок",
            "Wiring connections diagram" => "Схема соединений внешних проводок",
            "Wiring terminations diagram" => "Схема подключения внешних проводок",
            "Review the current source diagram and sheet" => {
                "Сверьте текущую схему и исходный лист"
            }
            "Pneumatic supply review" => "Сверка схемы пневмопитания",
            "Create pneumatic supply drawing" => "Создать чертёж пневмопитания",
            "Pneumatic supply drawing" => "Чертёж пневмопитания",
            "Add supply drawing sheet" => "Добавить лист схемы",
            "Remove supply drawing sheet" => "Удалить лист схемы",
            "Points on this sheet can be reassigned after removal" => {
                "Точки этого листа можно перенести на другой лист после удаления"
            }
            "Move sheet earlier" => "Переместить лист выше",
            "Move sheet later" => "Переместить лист ниже",
            "Duct continuation end" => "Конец межлистового перехода",
            "Duct continuation" => "Межлистовой переход",
            "Add duct continuation" => "Добавить переход",
            "Continuation duct name" => "Наименование воздуховода",
            "Select a continuation end" => "Выберите конец перехода",
            "Open continuation sheet" => "Открыть ответный лист",
            "Place at least one supply point on this drawing sheet" => {
                "Разместите точку сети на листе"
            }
            "Connect sheets with a matched duct continuation" => {
                "Соедините листы парным переходом воздуховода"
            }
            "Select two continuation ends on different drawing sheets" => {
                "Выберите два конца перехода на разных листах"
            }
            "Enter an air duct name for the continuation" => {
                "Укажите наименование воздуховода на переходе"
            }
            "Use a unique name for this air duct continuation" => {
                "Задайте уникальное наименование для перехода"
            }
            "The end is already used in another continuation" => "Конец уже занят другим переходом",
            "Link this duct end to its continuation on another sheet" => {
                "Свяжите конец воздуховода с продолжением на другом листе"
            }
            "Connect exactly one local duct to this continuation end" => {
                "Подключите к концу перехода один воздуховод этого листа"
            }
            "Both ends of the continued duct must have the same DN" => {
                "Укажите одинаковый DN на обоих листах перехода"
            }
            "Extend the continuation end beyond the drawing" => {
                "Вынесите конец перехода за пределы изображения схемы"
            }
            "Save pneumatic supply drawing" => "Сохранить чертёж пневмопитания",
            "Export pneumatic drawing PDF" => "Выпустить PDF схемы пневмопитания",
            "Remove pneumatic supply drawing" => "Удалить чертёж пневмопитания",
            "Pneumatic drawing preview" => "Предпросмотр схемы пневмопитания",
            "Pneumatic receiver characteristics" => "Характеристика пневмоприёмников",
            "Complete the pneumatic drawing title block" => {
                "Заполните основную надпись чертежа пневмопитания"
            }
            "Place the supply point on the drawing" => "Расположите точку сети на чертеже",
            "Keep the drawing clear of the frame and receiver table" => {
                "Освободите место у рамки и таблицы пневмоприёмников"
            }
            "Separate the coincident supply points" => "Разнесите совпадающие точки сети",
            "Use horizontal and vertical duct segments" => {
                "Проложите воздуховод горизонтальными и вертикальными отрезками"
            }
            "Separate the overlapping air ducts" => "Разведите накладывающиеся воздуховоды",
            "Route the air duct clear of unrelated supply points" => {
                "Проложите воздуховод в обход посторонних точек сети"
            }
            "Leave at least 2 mm between separate symbols" => {
                "Оставьте просвет не менее 2 мм между отдельными УГО"
            }
            "Leave at least 3 mm between parallel air lines" => {
                "Оставьте не менее 3 мм между параллельными линиями пневмопитания"
            }
            "Route the air duct around the symbol" => "Проложите воздуховод в обход УГО",
            "Separate overlapping pneumatic drawing labels" => "Разнесите перекрывающиеся надписи",
            "Move the label clear of the air duct" => "Уберите пересечение надписи с воздуховодом",
            "Move the label clear of the symbol" => "Уберите перекрытие надписи и УГО",
            "Pneumatic supply equipment" => "Оборудование пневмопитания",
            "Purge outlet" => "Продувка",
            "Enter the equipment number or documented designation" => {
                "Укажите номер оборудования или обозначение с обоснованием"
            }
            "Pneumatic equipment designation occurs more than once" => {
                "Обозначение оборудования пневмопитания повторяется"
            }
            "Approach the equipment port from the correct side and leave clearance" => {
                "Подведите воздуховод к порту с нужной стороны и оставьте место для УГО"
            }
            "Only one air duct may connect to each equipment port" => {
                "Подключите к каждому порту оборудования один воздуховод"
            }
            "Connect all required ports on this equipment" => {
                "Подключите все обязательные порты оборудования"
            }
            "High-pressure port" => "Порт высокого давления",
            "Documented designation" => "Обозначение по документации",
            "Designation basis" => "Основание для обозначения",
            "The receiver table leaves no room for the air network" => {
                "Таблица пневмоприёмников не оставляет места для сети"
            }
            "Duplicate supply entry" => "Дублировать запись сети",
            "Duct bends" => "Повороты воздуховода",
            "Add duct bend" => "Добавить поворот воздуховода",
            "Place selected point on the sheet" => "Разместить выбранную точку на листе",
            "Place a duct bend on the sheet" => "Поставить поворот воздуховода на листе",
            "Require pneumatic supply review" => "Требовать сверку схемы пневмопитания",
            "Attach the pneumatic schematic first" => "Сначала прикрепите принципиальную схему",
            "Save pneumatic supply review" => "Сохранить сверку пневмопитания",
            "Remove pneumatic supply review" => "Удалить сверку пневмопитания",
            "Remove supply entry" => "Убрать запись из сверки",
            "Pneumatic supply review confirmed" => "Схема пневмопитания прошла сверку",
            "Select a supply entry" => "Выберите запись пневмопитания",
            "Add supply sheet" => "Добавить лист пневмопитания",
            "Add supply point" => "Добавить точку сети",
            "Add supply duct" => "Добавить воздуховод",
            "Select reviewed supply equipment" => "Выберите сверенное оборудование",
            "Air ducts are unnumbered" => "Воздуховоды без номеров",
            "Receivers are listed without schematic symbols" => {
                "Пневмоприёмники указаны в таблице, без УГО на схеме питания"
            }
            "Receiver table is at the bottom" => "Таблица пневмоприёмников находится внизу листа",
            "Main air header" => "Главный коллектор",
            "Distribution air header" => "Распределительный коллектор",
            "Duct junction" => "Узел воздуховодов",
            "Pneumatic receiver" => "Пневмоприёмник",
            "Air header or junction name" => "Наименование коллектора или узла",
            "Header pressure" => "Давление в коллекторе",
            "Pressure above header line" => "Давление над линией коллектора",
            "Header airflow" => "Расход в коллекторе",
            "Flow below header line" => "Расход под линией коллектора",
            "Receiver airflow" => "Расход пневмоприёмника",
            "Position in the receiver table" => "Позиция в таблице пневмоприёмников",
            "Select a supply point" => "Выберите точку сети",
            "Select a supply sheet" => "Выберите лист пневмопитания",
            "Nominal diameter DN" => "Номинальный диаметр DN",
            "Reserve valve" => "Резервный вентиль",
            "Purge valve" => "Продувочный вентиль",
            "Air receiver vessel" => "Воздухосборник",
            "Pa" => "Па",
            "kPa" => "кПа",
            "MPa" => "МПа",
            "bar" => "бар",
            "m³/s" => "м³/с",
            "m³/h" => "м³/ч",
            "L/min" => "л/мин",
            "Nm³/h" => "нм³/ч",
            "NL/min" => "нл/мин",
            "Review the pneumatic supply schematic" => "Сверьте схему пневмопитания",
            "Select a reviewed supply sheet" => "Укажите сверенный лист пневмопитания",
            "Review the current pneumatic supply sheet" => {
                "Сверьте текущую редакцию листа пневмопитания"
            }
            "Add the main air header" => "Добавьте главный коллектор",
            "Enter receivers from the schematic table" => {
                "Внесите пневмоприёмники из таблицы схемы"
            }
            "Identify the air header" => "Укажите наименование коллектора",
            "Confirm that the air ducts are unnumbered" => {
                "Подтвердите отсутствие номеров воздуховодов"
            }
            "Confirm that receiver symbols are absent" => {
                "Подтвердите отсутствие УГО пневмоприёмников на схеме питания"
            }
            "Confirm the receiver table is at the bottom" => {
                "Подтвердите расположение таблицы пневмоприёмников внизу листа"
            }
            "Enter a positive nominal diameter" => "Укажите положительный номинальный диаметр",
            "Enter the air header pressure" => "Укажите давление в коллекторе",
            "Enter the air header flow" => "Укажите расход в коллекторе",
            "Confirm pressure is above the header line" => {
                "Подтвердите обозначение давления над линией коллектора"
            }
            "Confirm flow is below the header line" => {
                "Подтвердите обозначение расхода под линией коллектора"
            }
            "Receiver designation must match its current FSA position" => {
                "Обозначение пневмоприёмника должно совпадать с текущей позицией на ФСА"
            }
            "Receiver position occurs more than once" => "Позиция пневмоприёмника повторяется",
            "Enter the receiver type" => "Укажите тип пневмоприёмника",
            "Enter the receiver air consumption" => {
                "Укажите расход сжатого воздуха пневмоприёмника"
            }
            "Enter the receiver installation location" => "Укажите место установки пневмоприёмника",
            "Connect two different points of the air network" => {
                "Соедините две разные точки воздушной сети"
            }
            "No air path from a main header" => "Нет пути от главного коллектора",
            "Review the supply equipment mark on this schematic" => {
                "Сверьте обозначение оборудования пневмопитания на этой схеме"
            }
            "Supply equipment function differs from the reviewed designation" => {
                "Назначение оборудования не соответствует сверенной маркировке"
            }
            "Conductor designation review" => "Сверка обозначений жил",
            "Require review of every electrical conductor" => {
                "Требовать сверку всех электрических жил"
            }
            "Filter conductors" => "Фильтр по жилам",
            "Electrical schematic" => "Принципиальная электрическая схема",
            "Schematic element list" => "Перечень элементов схемы",
            "Component name" => "Наименование",
            "Note" => "Примечание",
            "Duplicate inventory no." => "Инв. № дубл.",
            "Ver." => "Вер.",
            "The schematic has more than one editable element list" => {
                "У схемы несколько редактируемых перечней"
            }
            "FSA position differs from the reviewed pneumatic device" => {
                "Позиция ФСА отличается от связанной при сверке схемы"
            }
            "Schematic element list requires changes" => "Проверьте перечень элементов схемы",
            "Element list title block" => "Основная надпись перечня элементов",
            "Select the source schematic" => "Выберите исходную принципиальную схему",
            "Product name" => "Наименование изделия",
            "Show schematic zones" => "Добавить графу «Зона»",
            "Save schematic element list" => "Сохранить перечень элементов",
            "Export element list PDF" => "Выпустить PDF перечня",
            "Remove editable element list" => "Удалить редактируемый перечень",
            "Preview element list" => "Предпросмотр перечня",
            "Select an element" => "Выберите элемент",
            "Add schematic element" => "Добавить элемент",
            "Add reviewed pneumatic positions" => "Добавить сверенные позиции пневмосхемы",
            "Positions separated by commas" => "Обозначения через запятую",
            "Instrument model" => "Тип прибора",
            "Installation group" => "Группа по месту установки",
            "Schematic zone" => "Зона",
            "FSA positions in the note" => "Позиции ФСА в примечании",
            "Remove schematic element" => "Удалить элемент",
            "Select the current source schematic revision" => {
                "Выберите текущую редакцию исходной схемы"
            }
            "Review the current pneumatic marks on the source" => {
                "Повторно сверьте обозначения на исходной пневмосхеме"
            }
            "Use the code of the source schematic element list" => {
                "Укажите код перечня элементов исходной схемы"
            }
            "Enter the product name for the element list" => {
                "Укажите наименование изделия для перечня"
            }
            "Add elements to the schematic list" => "Добавьте элементы в перечень схемы",
            "Enter the position from the source schematic" => {
                "Укажите обозначение из принципиальной схемы"
            }
            "Schematic position occurs in more than one entry" => {
                "Позиция схемы повторяется в перечне"
            }
            "Enter the element name" => "Укажите наименование элемента",
            "Enter the pneumatic instrument model" => "Укажите тип пневматического прибора",
            "Enter the document defining this component" => {
                "Укажите документ, по которому применён элемент"
            }
            "Enter the schematic zone" => "Укажите зону схемы",
            "Enable the zone column to print entered zones" => {
                "Включите графу «Зона» для указанных зон"
            }
            "Review this position on the pneumatic schematic" => {
                "Сверьте эту позицию на пневматической схеме"
            }
            "Add the reviewed pneumatic position to the list" => {
                "Добавьте сверенную пневматическую позицию в перечень"
            }
            "Divide the element entry so it fits on one sheet" => {
                "Разбейте строку перечня, чтобы она поместилась на листе"
            }
            "Position designation" => "Поз. обозначение",
            "Document letter" => "Лит.",
            "Technical review" => "Т. контр.",
            "Schematic designations" => "Обозначения на принципиальной схеме",
            "Schematic discipline" => "Вид принципиальной схемы",
            "Unspecified schematic discipline" => "Вид схемы не задан",
            "Pneumatic schematic" => "Принципиальная пневматическая схема",
            "Combined electrical and pneumatic schematic" => {
                "Комбинированная электрическая и пневматическая схема"
            }
            "Select a pneumatic mark" => "Выберите обозначение",
            "Add pneumatic mark" => "Добавить обозначение",
            "Pneumatic designation confirmed" => "Обозначение подтверждено",
            "Save pneumatic review" => "Сохранить сверку обозначения",
            "Remove pneumatic review" => "Удалить сверку обозначения",
            "Other documented pneumatic instrument" => "Прибор по технической документации",
            "Sensor" => "Датчик",
            "Secondary measuring instrument" => "Вторичный измерительный прибор",
            "Indicating measuring mechanism" => "Показывающий измерительный механизм",
            "Recording measuring mechanism" => "Самопишущий измерительный механизм",
            "Measuring device" => "Измерительное устройство",
            "Manual setpoint device" => "Ручной задатчик",
            "Control station" => "Станция управления",
            "Program setpoint device" => "Программный задатчик",
            "Pneumatic controller" => "Регулирующее устройство",
            "Ratio controller" => "Регулятор соотношения",
            "Power amplifier" => "Усилитель мощности",
            "Algebraic summing device" => "Блок алгебраического суммирования",
            "Lead device" => "Устройство предварения",
            "Constant gain device" => "Устройство умножения на постоянный коэффициент",
            "Signal limiter" => "Блок ограничения сигнала",
            "Pneumatic alarm" => "Пневматический сигнализатор",
            "Pneumatic display" => "Пневмотабло",
            "Switching relay" => "Реле переключения",
            "Control panel" => "Панель управления",
            "Positioner" => "Позиционер",
            "Check pressure gauge" => "Контрольный манометр",
            "Air filter" => "Воздушный фильтр",
            "Air pressure regulator" => "Стабилизатор давления воздуха",
            "Pneumatic shutoff valve" => "Запорный вентиль",
            "Remote manual control button" => "Кнопка ручного дистанционного управления",
            "Automatic control button" => "Кнопка автоматического управления",
            "Program control button" => "Кнопка программного регулирования",
            "Controller on button" => "Кнопка включения регулятора",
            "Controller off button" => "Кнопка отключения регулятора",
            "Instrument number" => "Порядковый номер прибора",
            "Documented prefix" => "Буквенный код из документации",
            "Technical source" => "Источник в технической документации",
            "Expected designation" => "Ожидаемое обозначение",
            "Mark on sheet" => "Обозначение на листе",
            "Select a device" => "Выберите прибор",
            "Pneumatic fittings" => "Присоединительные штуцеры",
            "Fitting" => "Штуцер",
            "Fitting from instrument documentation" => "Штуцер по документации прибора",
            "Program fitting" => "Программа",
            "Output fitting" => "Выход",
            "Signal input fitting" => "Вход переменной",
            "Supply enable relay fitting" => "К реле включения пневмопитания",
            "Setpoint fitting" => "Задание",
            "Actuator fitting" => "К исполнительному механизму",
            "Numbered fitting" => "Порядковый номер",
            "Remove fitting" => "Удалить штуцер",
            "Documented fitting designation" => "Обозначение штуцера в документации",
            "Add fitting" => "Добавить штуцер",
            "Review the pneumatic designations on this schematic" => {
                "Сверьте обозначения на пневматической схеме"
            }
            "Review the current pneumatic schematic and sheet" => {
                "Сверьте текущую пневматическую схему и лист"
            }
            "Review the current FSA device position" => "Сверьте текущую позицию прибора на ФСА",
            "Pneumatic designation differs from the expected mark" => {
                "Обозначение прибора отличается от ожидаемого"
            }
            "Instrument designation occurs twice on the sheet" => {
                "Обозначение прибора повторяется на листе"
            }
            "Fitting designation differs from the expected mark" => {
                "Обозначение штуцера отличается от ожидаемого"
            }
            "Number the fittings with the same function" => {
                "Пронумеруйте штуцеры одного назначения"
            }
            "Fitting designation is repeated" => "Обозначение штуцера повторяется",
            "Designation on the schematic" => "Обозначение жилы на схеме",
            "Save conductor review" => "Сохранить сверку жилы",
            "Remove conductor review" => "Удалить сверку жилы",
            "Conductor designation confirmed" => "Обозначение жилы подтверждено",
            "Wiring conductors referring to this schematic" => {
                "Жилы внешних проводок со ссылкой на эту схему"
            }
            "No electrical conductors to review" => "Нет электрических жил для сверки",
            "Review the current wiring conductor and contacts" => {
                "Сверьте жилу и контакты в текущей редакции документа"
            }
            "Review this conductor against the electrical schematic" => {
                "Сверьте эту жилу с принципиальной электрической схемой"
            }
            "Enter the designation on the wiring document" => {
                "Укажите обозначение жилы в документе внешних проводок"
            }
            "Wiring and schematic conductor designations differ" => {
                "Обозначения жилы во внешней проводке и на схеме различаются"
            }
            "Review the current electrical schematic and sheet" => {
                "Сверьте текущую принципиальную электрическую схему и лист"
            }
            "Review the conductor designation in Package checks" => {
                "Сверьте обозначение жилы в разделе проверок комплекта"
            }
            "Review the current destination drawing and sheet" => "Сверьте связанный чертёж и лист",
            "Review the current FSA position on the diagram" => {
                "Сверьте на схеме действующую позицию ФСА"
            }
            "Select a reference" => "Выбрать ссылку",
            "Add diagram reference" => "Добавить ссылку со схемы",
            "Source on the diagram" => "Исходный лист схемы",
            "Designation on the source diagram" => "Обозначение на исходном листе",
            "Confirm diagram reference" => "Подтвердить ссылку со схемы",
            "Diagrams referring to this drawing" => "Схемы со ссылкой на этот чертёж",
            "Wiring runs referring to this drawing" => "Проводки со ссылкой на этот чертёж",
            "Drawing review required" => "Требуется повторная сверка",
            "Routing address" => "Адрес прокладки",
            "Add layout address" => "Добавить адрес прокладки",
            "Link installation drawing" => "Связать с чертежом установки",
            "Confirm wiring drawing references" => "Подтвердить ссылки на чертежи",
            "Clear drawing review" => "Снять подтверждение чертежей",
            "Apply the wiring table before confirming its drawings" => {
                "Примените таблицу проводок перед сверкой чертежей"
            }
            "Select a drawing" => "Выбрать чертёж",
            "Drawing unavailable" => "Чертёж недоступен",
            "Use current drawing revision" => "Выбрать текущую редакцию",
            "Go to drawing document" => "Открыть карточку чертежа",
            "Sheet or CAD layout" => "Лист или вид САПР",
            "Drawing or sheet changed. Review the current drawing" => {
                "Чертёж или лист изменился. Сверьте ссылку"
            }
            "Wiring route changed. Review its layout addresses" => {
                "Трасса изменилась. Сверьте адреса прокладки"
            }
            "Source equipment changed. Review its installation drawing" => {
                "Исходный прибор изменился. Сверьте чертёж установки"
            }
            "Drawing references do not fit on one Form 7 page" => {
                "Ссылки не помещаются в строку формы 7 на одном листе"
            }
            "Reference to a cancelled sheet" => "Ссылка на аннулированный лист",
            "Record individual sheet changes" => "Зарегистрировать изменения листов",
            "Specify original register sheet count" => "Указать число листов исходной ведомости",
            "Full document replacement" => "Замена всего документа",
            "Individual sheets" => "Отдельные листы",
            "Published text sheets" => "Номера листов текстового документа",
            "The drawing register and table sheets do not match the published numbering" => {
                "Листы ведомости и таблиц не соответствуют нумерации выпуска"
            }
            "Pin the published text sheets before editing individual sheets" => {
                "Зафиксируйте исходный выпуск перед изменением отдельных листов"
            }
            "Pin published text sheets" => "Зафиксировать исходный выпуск",
            "Pin published pneumatic sheets" => "Зафиксировать выпущенные листы пневмопитания",
            "Published pneumatic revision" => "Исходная редакция схемы пневмопитания",
            "Clear unused pneumatic baseline" => "Снять фиксацию исходного выпуска пневмопитания",
            "Replace pneumatic sheet" => "Заменить лист пневмопитания",
            "Append pneumatic sheet" => "Добавить лист пневмопитания в выпуск",
            "Cancel pneumatic sheet" => "Аннулировать лист пневмопитания",
            "Record changes to this published pneumatic sheet" => {
                "Зарегистрируйте изменение этого листа пневмопитания"
            }
            "Check the pneumatic sheet history" => "Проверьте историю листов пневмопитания",
            "Link the general working data for the register" => {
                "Свяжите ведомость с общими данными комплекта"
            }
            "Add a working drawing register continuation" => {
                "Добавьте лист продолжения ведомости рабочих чертежей"
            }
            "Added sheet numbering" => "Номера добавленных листов",
            "Duplicate item" => "Дублировать строку",
            "Move up" => "Переместить выше",
            "Move down" => "Переместить ниже",
            "Enter a positive decimal quantity or mass" => {
                "Введите положительное количество или массу"
            }
            "Specification code must be blank for custom manufacture" => {
                "При индивидуальном изготовлении оставьте код продукции пустым"
            }
            "Specification type must be blank for custom manufacture" => {
                "При индивидуальном изготовлении оставьте графу типа пустой"
            }
            "Missing specification field" => "Заполните графу спецификации",
            "Specification item does not fit on a sheet" => {
                "Строка спецификации не помещается на листе"
            }
            "Add at least one specification item" => "Добавьте хотя бы одну строку спецификации",
            "Check the specification designation" => "Уточните обозначение спецификации",
            "Specification checks need attention" => "Уточните данные спецификации",
            "Ambiguous FSA position" => "Позиция ФСА неоднозначна",
            "Missing FSA position" => "Позиция ФСА отсутствует",
            "Use current FSA position" => "Применить действующую позицию ФСА",
            "No FSA position link" => "Без связи с ФСА",
            "Select FSA position" => "Выбрать позицию ФСА",
            "Specification supplied with equipment" => {
                "Средства автоматизации, поставляемые комплектно с оборудованием"
            }
            "Specification installation products" => "Монтажные изделия",
            "Specification materials" => "Материалы",
            "Specification pipe fittings" => "Трубопроводная арматура",
            "Specification pipes" => "Трубы",
            "Specification cables" => "Кабели и провода",
            "Specification electrical equipment" => "Электроаппараты",
            "Specification panels" => "Щиты и пульты",
            "Specification control systems" => "Комплексы технических средств",
            "Specification instruments" => "Приборы",
            "Custom manufactured equipment" => "Индивидуальное изготовление",
            "Ordered under specification" => "Заказывается по спецификации",
            "Specification note" => "Примечание",
            "Specification mass" => "Масса 1 ед., кг",
            "Specification quantity" => "Кол.",
            "Specification unit" => "Ед. измерения",
            "Specification supplier" => "Поставщик",
            "Specification product code" => "Код продукции",
            "Specification type" => "Тип, марка, обозначение документа, опросного листа",
            "Specification description" => "Наименование и техническая характеристика",
            "Specification position" => "Поз.",
            "Specification group" => "Группа или подраздел",
            "Specification part" => "Часть спецификации",
            "Specification grouping and ordering" => "Разделение на группы и заказ",
            "Specification PDF preview" => "Предпросмотр PDF спецификации",
            "Specification title block" => "Основная надпись спецификации",
            "Specification item" => "Строка спецификации",
            "Add specification item" => "Добавить строку спецификации",
            "Remove editable specification" => "Удалить редактируемую спецификацию",
            "Export specification PDF" => "Выпустить PDF спецификации",
            "Apply specification" => "Применить спецификацию",
            "Referenced specification from another discipline" => {
                "Ссылочная спецификация смежной дисциплины"
            }
            "Ordering positions from this specification" => "Позиции заказа из этой спецификации",
            "Ordering positions confirmed for this revision" => {
                "Позиции заказа сверены с редакцией"
            }
            "Recheck the ordering specification revision" => {
                "Сверьте новую редакцию спецификации заказа"
            }
            "Confirm ordering positions" => "Подтвердить позиции заказа",
            "Add ordering position" => "Добавить позицию заказа",
            "Ordering position" => "Позиция заказа",
            "Remove ordering position review" => "Снять подтверждение позиций заказа",
            "Open ordering specification" => "Открыть спецификацию заказа",
            "Choose reviewed ordering position" => "Выбрать проверенную позицию заказа",
            "Remove ordering reference" => "Убрать связь с позицией заказа",
            "No ordering positions have been reviewed" => {
                "Сначала сверьте позиции в спецификации смежной дисциплины"
            }
            "Ordering specification is missing" => "Спецификация заказа отсутствует",
            "Recheck the reviewed ordering position" => {
                "Повторно подтвердите соответствие позиции заказа"
            }
            "Ordering product does not match the specification item" => {
                "Номенклатура позиции заказа не совпадает"
            }
            "Ordering quantity uses a different unit" => {
                "Единицы измерения заказа и спецификации расходятся"
            }
            "Ordering quantity does not cover the linked items" => {
                "Количество в заказе меньше суммы по связанным строкам"
            }
            "Start a new specification sheet here" => {
                "Начать новый лист спецификации с этой строки"
            }
            "Create editable specification" => "Создать редактируемую спецификацию",
            "Editable equipment specification" => "Редактируемая спецификация оборудования",
            "External PDF sheet review" => "Сверка листов подключённого PDF",
            "Review the current PDF sheet numbers" => "Сверьте номера листов текущего PDF",
            "Record the changes to the reviewed PDF" => "Зарегистрируйте изменения сверенного PDF",
            "PDF page outside the reviewed file" => "Страница PDF за пределами сверенного файла",
            "The attached PDF page count could not be verified" => {
                "Не удалось проверить число страниц подключённого PDF"
            }
            "PDF sheet numbers confirmed" => "Номера листов PDF подтверждены",
            "Compare each printed sheet number with the attached PDF" => {
                "Сверьте каждый печатный номер листа с подключённым PDF"
            }
            "Confirm PDF sheet numbers" => "Подтвердить номера листов PDF",
            "Clear external PDF baseline" => "Снять фиксацию исходного выпуска PDF",
            "Consecutive (4, 5)" => "Очередные (4, 5)",
            "Printed sheet" => "Печатный номер листа",
            "Attach a new PDF revision to record sheet changes" => {
                "Для записи изменения приложите PDF новой редакции"
            }
            "Add sheet at end" => "Добавить лист в конец",
            "Number clauses" => "Нумеровать пункты",
            "Add clause" => "Добавить пункт",
            "Insert clause after" => "Вставить после",
            "Add subclause" => "Добавить подпункт",
            "Exclude clause" => "Исключить пункт",
            "Exclude this clause and its subclauses from the printed document" => {
                "Убрать пункт и его подпункты из печатного документа"
            }
            "Excluded clause numbers" => "Номера исключённых пунктов",
            "Numeric (3.1)" => "Цифры (3.1)",
            "Russian letters (3а)" => "Русские буквы (3а)",
            "Remove unused text numbering" => "Снять фиксацию исходного выпуска",
            "Set a new document revision before recording changes to pinned sheets" => {
                "Укажите новую редакцию документа, чтобы зарегистрировать изменения листов"
            }
            "Text document page count differs from the sheet record" => {
                "Количество свёрстанных листов отличается от записи об изменении"
            }
            "Record the changes to these text sheets" => "Зарегистрируйте изменения этих листов",
            "Modify text sheet" => "Изменить лист",
            "Replace text sheet" => "Заменить лист",
            "Add suffix sheet after" => "Добавить лист с дополнительным номером",
            "Cancel text sheet" => "Аннулировать лист",
            "Affected area count" => "Число изменённых участков",
            "Published sheet numbering" => "Номера листов рабочего документа",
            "Replace FSA sheet" => "Заменить лист ФСА",
            "Append FSA sheet" => "Добавить лист ФСА",
            "Cancel FSA sheet" => "Аннулировать лист ФСА",
            "Add register continuation" => "Добавить лист продолжения ведомости",
            "Record the current document revision" => {
                "Зарегистрируйте изменение действующей редакции"
            }
            "Update the general data under the same authorization" => {
                "Уточните общие данные по тому же разрешению"
            }
            "Change number" => "Номер изменения",
            "Change authorization" => "Разрешение на внесение изменений",
            "Change authorization register" => "Реестр разрешений на внесение изменений",
            "The authorization does not cover this document change" => {
                "Разрешение не охватывает это изменение документа"
            }
            "Correct the sheet list in the authorization" => {
                "Уточните перечень листов в разрешении"
            }
            "Register the change authorization" => "Регистрация разрешения",
            "Select authorization from register" => "Выбрать разрешение из реестра",
            "Authorization" => "Разрешение",
            "Draft" => "Черновик",
            "Registered" => "Зарегистрировано",
            "New change authorization" => "Новое разрешение",
            "Authorization sequence" => "Номер по журналу",
            "Year" => "Год",
            "Construction project" => "Наименование объекта строительства",
            "Department" => "Подразделение",
            "Package document" => "Документ комплекта",
            "Sheets (blank for all)" => "Листы (пусто для всех)",
            "Change description" => "Содержание изменения",
            "Reason code" => "Код причины",
            "Improvements" => "Введение усовершенствований",
            "Changes to standards and regulations" => "Изменение стандартов и норм",
            "Additional customer requirements" => "Дополнительные требования заказчика",
            "Correction of errors" => "Устранение ошибок",
            "Other reasons" => "Другие причины",
            "Add authorization row" => "Добавить изменение",
            "Authorization participants" => "Составление и согласование разрешения",
            "Change applied by" => "Изм. внёс",
            "Prepared by" => "Составил",
            "Chief engineer" => "ГИП",
            "Approved" => "Утв.",
            "Date (YYYY-MM-DD)" => "Дата (ГГГГ-ММ-ДД)",
            "Coordination" => "Согласование",
            "Organization or department" => "Организация или подразделение",
            "Job title" => "Должность",
            "Add reviewer" => "Добавить согласующего",
            "Pages" => "Листов",
            "Save authorization draft" => "Сохранить черновик разрешения",
            "Remove authorization draft" => "Удалить черновик разрешения",
            "Duplicate as authorization draft" => "Создать черновик на основе разрешения",
            "This authorization number is already in the register" => {
                "Такой номер разрешения уже есть в реестре"
            }
            "Enter the date from the organization’s register after approval" => {
                "После утверждения укажите дату из журнала организации"
            }
            "Registration date (YYYY-MM-DD)" => "Дата регистрации (ГГГГ-ММ-ДД)",
            "Save authorization registration" => "Сохранить запись о регистрации",
            "Save application record" => "Сохранить сведения о внесении изменения",
            "Save authorization PDF" => "Сохранить разрешение в PDF",
            "Authorization PDF saved" => "PDF разрешения сохранён",
            "Date of change" => "Дата внесения изменения",
            "Record full document replacement" => "Зарегистрировать замену документа",
            "Remove latest change record" => "Удалить последнюю запись об изменении",
            "Change registration table" => "Таблица регистрации изменений",
            "Sheet numbers" => "Номера листов",
            "Changed sheets" => "Изменённые",
            "Replacement sheets" => "Заменённые",
            "New sheets" => "Новые",
            "Cancelled sheets" => "Аннулированные",
            "Sheets in document" => "Всего листов в документе",
            "All sheets" => "Все",
            "General notes and registers" => "Общие данные",
            "Agreed" => "Согласовано",
            "Original inventory no." => "Инв. № подл.",
            "Signature and date" => "Подп. и дата",
            "Replaced inventory no." => "Взам. инв. №",
            "Additional title block fields" => "Дополнительные графы основной надписи",
            "Building or structure" => "Здание или сооружение",
            "Customer organization" => "Организация-заказчик",
            "Date accepted for archiving" => "Дата приёмки на хранение",
            "Title block signatories" => "Ответственные лица",
            "Use the signature cells when signing the document" => {
                "Графы подписей заполняют при подписании документа"
            }
            "First specialist" => "Первый специалист",
            "Second specialist" => "Второй специалист",
            "Approval rows" => "Согласование на поле для подшивки",
            "Add approval row" => "Добавить согласующего",
            "Signatory role" => "Должность",
            "Signatory surname" => "Фамилия",
            "Signing date" => "Дата подписания",
            "Safety review pending" => "Оценка применимости не завершена",
            "Recorded from project documents" => "Сведения приведены по проектным документам",
            "Not applicable according to project documents" => {
                "Не применяется по проектным документам"
            }
            "Indoor zone" => "Зона в помещении",
            "Outdoor installation zone" => "Зона наружной установки",
            "Explosive atmosphere zone" => "Взрывоопасная зона",
            "Fire hazard zone" => "Пожароопасная зона",
            "Industrial safety characteristics" => {
                "Особые характеристики промышленной безопасности"
            }
            "Explosive atmosphere and fire hazard zones" => "Взрывоопасные и пожароопасные зоны",
            "Zone designation" => "Обозначение зоны",
            "Zone environment" => "Размещение зоны",
            "Hazard kind" => "Вид опасности",
            "Zone class" => "Класс зоны",
            "Zone location" => "Место размещения зоны",
            "Zone boundaries" => "Границы зоны",
            "Explosive mixture category" => "Категория взрывоопасной смеси",
            "Explosive mixture group" => "Группа взрывоопасной смеси",
            "Safety review basis" => "Основание и источник сведений",
            "Hazard zone" => "Зона",
            "Zone boundary drawing" => "Чертёж границ зоны",
            "Explosive mixture" => "Взрывоопасная смесь",
            "Mixture category" => "Категория смеси",
            "Mixture group" => "Группа смеси",
            "Safety information under clause 5.2.4" => "Промышленная безопасность по п. 5.2.4",
            "Record industrial safety information" => "Внести сведения о промышленной безопасности",
            "Industrial safety characteristic" => "Особая характеристика промышленной безопасности",
            "Add safety characteristic" => "Добавить особую характеристику",
            "Remove hazard zone" => "Удалить зону",
            "Add hazard zone" => "Добавить зону",
            "Add explosive mixture" => "Добавить взрывоопасную смесь",
            "No boundary drawing selected" => "Чертёж границ не выбран",
            "Confirm current drawing revision" => "Подтвердить действующую редакцию чертежа",
            "Specify the safety review decision" => "Укажите решение о применимости",
            "Enter the safety review basis" => "Укажите основание и источник сведений",
            "Add a reviewed entry" => "Добавьте сведения из проектных документов",
            "Zone designation is already in use" => "Обозначение зоны уже используется",
            "Enter at least one explosive mixture" => "Укажите хотя бы одну взрывоопасную смесь",
            "Remove explosive mixtures from this fire zone" => {
                "Уберите смеси из карточки пожароопасной зоны"
            }
            "Boundary drawing is missing" => "Чертёж границ отсутствует в комплекте",
            "Revision" => "Редакция",
            "Working drawings register" => "Ведомость рабочих чертежей документа",
            "General working data, see" => "Общие данные по рабочим чертежам см.",
            "Sheet outside the working package" => "Лист вне рабочего комплекта",
            "Package drawing publication" => "Выпуск документа ФСА",
            "Package drawing requires changes. See package checks." => {
                "Документ ФСА требует доработки. См. проверку комплектности."
            }
            "Package drawing saved" => "Документ ФСА сохранён",
            "External drawing register check" => "Сверка ведомости внешнего чертежа",
            "Choose one general-data document for the working package" => {
                "Укажите один документ общих данных для рабочего комплекта"
            }
            "Confirm the register and the general-data reference" => {
                "Подтвердите ведомость и ссылку на общие данные"
            }
            "Review the replacement drawing" => {
                "Сверьте ведомость и ссылку в новой редакции чертежа"
            }
            "Review the drawing against the current general-data designation" => {
                "Сверьте ссылку с действующим обозначением общих данных"
            }
            "Register and general-data reference confirmed" => {
                "Ведомость и ссылка на общие данные подтверждены"
            }
            "Form 1 sheet" => "Лист с ведомостью по форме 1",
            "Sheet with the reference" => "Лист со ссылкой",
            "Confirm both entries in the attached drawing" => {
                "Подтвердить ведомость и ссылку во вложении"
            }
            "Clear register confirmation" => "Снять подтверждение",
            "Reviewer" => "Проверил",
            "Register of main working documents" => {
                "Ведомость документов основного комплекта рабочих чертежей"
            }
            "Register of referenced and appended documents" => {
                "Ведомость ссылочных и прилагаемых документов"
            }
            "Referenced documents" => "Ссылочные документы",
            "Appended documents" => "Прилагаемые документы",
            "Appended document" => "Прилагаемый документ",
            "Register of main working sets" => "Ведомость основных комплектов рабочих чертежей",
            "General instructions" => "Общие указания",
            "Document name" => "Наименование",
            "Designation" => "Обозначение",
            "General data preview" => "Предпросмотр общих данных",
            "General data requires changes" => "Общие данные требуют доработки",
            "Create editable general data" => "Создать редактируемые общие данные",
            "Apply general data" => "Применить общие данные",
            "Remove editable general data" => "Удалить редактируемые общие данные",
            "Export general data PDF" => "Выпустить PDF общих данных",
            "Export draft PDF" => "Сохранить черновой PDF",
            "General data saved" => "Общие данные сохранены",
            "Project object" => "Объект проектирования",
            "Publication stage" => "Стадия",
            "Documents in the registers" => "Состав ведомостей",
            "Add register row" => "Добавить строку ведомости",
            "Enter the project object" => "Укажите объект проектирования",
            "Enter the design organization" => "Укажите проектную организацию",
            "Enter the publication stage" => "Укажите стадию",
            "Enter the general instructions" => "Заполните общие указания",
            "Required document is missing" => "Отсутствует обязательный документ",
            "Document has no content to issue" => {
                "Документу не назначены листы или файл для выпуска"
            }
            "Referenced document is already included in the package" => {
                "Ссылочный документ уже включён в комплект"
            }
            "Form 7 · Wiring connections" => "Форма 7 · Таблица соединений внешних проводок",
            "Form 8 · Electrical terminations" => {
                "Форма 8 · Таблица подключения электрических проводок"
            }
            "Form 8 · Tubing terminations" => "Форма 8 · Таблица подключения трубных проводок",
            "List of elements" => "Перечень элементов",
            "Name and designation" => "Наименование и обозначение",
            "Qty." => "Кол.",
            "Notes" => "Примечание",
            "Technical requirements" => "Технические требования",
            "Layout technical requirements" => "Технические требования к чертежу расположения",
            "Building and process source drawings" => {
                "Исходные строительные и технологические чертежи"
            }
            "Source drawing" => "Исходный чертёж",
            "Developing organization" => "Организация-разработчик",
            "Add source drawing" => "Добавить исходный чертёж",
            "Enter the source drawing designation and developer" => {
                "Укажите обозначение и разработчика исходного чертежа"
            }
            "Joint routing of electrical wiring" => "Совместная прокладка электрических проводок",
            "Source wiring connection diagram" => "Исходная схема внешних соединений",
            "Source wiring connection diagrams" => "Исходные схемы внешних соединений",
            "Add source wiring connection diagram" => "Добавить исходную схему внешних соединений",
            "Select an available external wiring connection diagram" => {
                "Выберите доступную схему внешних соединений"
            }
            "Confirm the current wiring connection diagram revision" => {
                "Подтвердите текущую редакцию схемы внешних соединений"
            }
            "Confirm current connection diagram revision" => "Подтвердить текущую редакцию схемы",
            "Open document" => "Открыть документ",
            "Installation rules" => "Правила монтажа",
            "Installation rule" => "Правило монтажа",
            "Add installation rule" => "Добавить правило монтажа",
            "Enter the installation rule reference" => "Укажите ссылку на правило монтажа",
            "Penetration sealing" => "Уплотнение проходов",
            "Add element" => "Добавить элемент",
            "Add requirement" => "Добавить требование",
            "Remove row" => "Удалить строку",
            "Cable and tube runs" => "Кабели, жгуты и трубы",
            "Wiring table preview" => "Предпросмотр таблиц проводок",
            "External electrical wiring overview" => "Схема структуры внешних электропроводок",
            "Create an editable wiring table first" => {
                "Сначала создайте редактируемую таблицу проводок"
            }
            "Create wiring overview" => "Создать схему структуры",
            "Open source wiring table" => "Открыть исходную таблицу проводок",
            "Trunk wiring representation is applicable (5.6.2.8)" => {
                "Допустимо упрощённое изображение магистральных электропроводок по п. 5.6.2.8"
            }
            "Apply wiring overview" => "Применить изменения схемы",
            "Export wiring overview PDF" => "Выпустить схему структуры в PDF",
            "Wiring overview preview" => "Предпросмотр схемы структуры",
            "Remove editable wiring overview" => "Удалить редактируемую схему структуры",
            "Automatic placement" => "Автоматическое размещение",
            "Remove missing equipment placements" => {
                "Удалить координаты отсутствующего оборудования"
            }
            "Wiring overview routes" => "Трассы проводок на схеме",
            "Add bend" => "Добавить изгиб",
            "Remove missing wiring routes" => "Удалить трассы отсутствующих проводок",
            "Wiring trays and ducts" => "Лотки и короба проводок",
            "Equipment representation" => "Оформление оборудования",
            "Compound panels · Form 6" => "Составные щиты и пульты · форма 6",
            "Add compound panel" => "Добавить составной щит или пульт",
            "Compound panel name" => "Наименование щита или пульта",
            "Remove compound panel" => "Удалить составной щит или пульт",
            "Panel top-left corner" => "Левый верхний угол щита",
            "Add panel section" => "Добавить секцию",
            "Section of compound panel" => "Секция составного щита",
            "Use compound panel reference" => "Общая ссылка составного щита",
            "Common termination drawing" => "Общая схема подключения щита",
            "Specify the compound panel name and at least two sections" => {
                "Укажите наименование щита и добавьте хотя бы две секции"
            }
            "Confirm a termination drawing for the compound panel" => {
                "Подтвердите схему подключения составного щита"
            }
            "Choose a panel equipment position from the source table" => {
                "Выберите позицию секции щита из исходной таблицы"
            }
            "Keep the compound panel and its title inside the drawing area" => {
                "Разместите щит и его наименование в поле чертежа"
            }
            "Make room for the section name and termination sheets" => {
                "Освободите место для наименования секции и номеров листов подключения"
            }
            "Route the wiring to the right side of the panel section" => {
                "Подведите проводку к правой стороне секции щита"
            }
            "Default equipment symbol" => "Обозначение оборудования по умолчанию",
            "Terminations on this sheet" => "Подключения на этом листе",
            "Remove unavailable inline terminations" => "Удалить недоступные подключения с листа",
            "Select an equipment position with electrical wiring and its default symbol" => {
                "Выберите позицию с электропроводкой и обычным обозначением оборудования"
            }
            "Show cable only" => "Показывать только кабель",
            "Show terminations to the left" => "Показывать подключения слева",
            "Show terminations to the right" => "Показывать подключения справа",
            "Inline terminations require a position with the default equipment symbol" => {
                "Подключения на листе доступны для позиции с обычным обозначением оборудования"
            }
            "Select electrical wiring that ends at this position" => {
                "Выберите электропроводку, которая подходит к этой позиции"
            }
            "Fill in conductor designations and contacts in the wiring table" => {
                "Заполните обозначения жил и выводов в таблице проводок"
            }
            "Move the equipment or select another side for its inline terminations" => {
                "Переместите оборудование или измените сторону подключения"
            }
            "Route the cable to the selected side of its inline terminations" => {
                "Подведите кабель к подключениям с выбранной стороны"
            }
            "Wiring crosses an inline termination" => "Проводка пересекает изображение подключений",
            "Link to termination drawing" => "Ссылка на схему подключения",
            "Select the termination drawing" => "Выберите схему подключения",
            "Open termination drawing" => "Открыть схему подключения",
            "Physical sheet in the attached PDF" => "Физический лист в приложенном PDF",
            "Pull box with branches" => "Протяжная коробка с ответвлениями",
            "Pull box number and type" => "Номер и тип протяжной коробки",
            "Trunk wiring" => "Общая проводка",
            "Branch wiring" => "Ответвления проводок",
            "Remove missing branch wiring" => "Удалить отсутствующие ответвления",
            "Remove drawing data for missing or linked equipment" => {
                "Удалить оформление отсутствующих позиций и приборов ФСА"
            }
            "Select equipment without a linked instrument above" => {
                "Выберите выше оборудование без связи с прибором ФСА"
            }
            "Remove equipment drawing data for a missing position" => {
                "Удалите оформление отсутствующей позиции оборудования"
            }
            "Keep the FSA symbol for the linked instrument" => {
                "Сохраните условное обозначение связанного прибора ФСА"
            }
            "Confirm a current termination drawing and its sheets for this equipment" => {
                "Подтвердите актуальную схему и листы подключения этого оборудования"
            }
            "Specify the pull box number and type" => "Укажите номер и тип протяжной коробки",
            "Choose the electrical trunk and all branches connected to the pull box" => {
                "Выберите общую электрическую проводку и все ответвления протяжной коробки"
            }
            "Separate the wiring entry points at the pull box" => {
                "Разведите места входа проводок в протяжную коробку"
            }
            "Make room for the pull box leader and marking" => {
                "Освободите место для выноски и обозначения протяжной коробки"
            }
            "Remove trays and ducts for missing routes" => {
                "Удалить лотки и короба отсутствующих проводок"
            }
            "Select a wiring route above" => "Выберите проводку выше",
            "Wiring tray" => "Лоток",
            "Position along route" => "Положение вдоль трассы",
            "Position is measured from the first equipment position" => {
                "Отсчёт от первой позиции оборудования"
            }
            "Add wiring tray" => "Добавить лоток",
            "Add wiring duct" => "Добавить короб",
            "Choose an existing route for the tray or duct" => {
                "Выберите существующую проводку для лотка или короба"
            }
            "Place the tray or duct on a straight section away from bends" => {
                "Разместите лоток или короб на прямом участке вдали от изгибов"
            }
            "Move the tray or duct away from the drawing boundary and other elements" => {
                "Отодвиньте лоток или короб от края схемы и других элементов"
            }
            "Automatic wiring route" => "Автоматическая трасса",
            "Confirm applicability of the trunk wiring representation" => {
                "Подтвердите применимость упрощённого изображения магистральных проводок"
            }
            "Select an editable working wiring table" => {
                "Выберите редактируемую таблицу проводок из рабочего комплекта"
            }
            "Confirm the current wiring table revision" => {
                "Подтвердите текущую редакцию таблицы проводок"
            }
            "Correct the source wiring table before release" => {
                "Исправьте исходную таблицу проводок до выпуска"
            }
            "Complete document change registration" => "Завершите регистрацию изменений документа",
            "Use a separate source table for electrical wiring" => {
                "Используйте отдельную таблицу для электропроводок"
            }
            "The wiring overview has no electrical connections" => {
                "На схеме структуры нет электропроводок"
            }
            "Specify two different positions for the wiring row" => {
                "Задайте разные позиции на концах проводки в указанной строке"
            }
            "Inconsistent equipment identification" => {
                "Расходятся данные об оборудовании с указанной позицией"
            }
            "Update the instrument position in the source table" => {
                "Уточните позицию прибора в исходной таблице"
            }
            "Link the wiring endpoint to its FSA instrument" => {
                "Привяжите конец проводки к прибору ФСА"
            }
            "Too many objects for a single overview sheet" => {
                "Элементы схемы превышают пределы для одного листа"
            }
            "Remove the placement of missing equipment" => {
                "Удалите координаты отсутствующего оборудования"
            }
            "Remove the route of missing wiring" => "Удалите трассу отсутствующей проводки",
            "Move equipment inside the drawing area" => "Переместите оборудование в поле чертежа",
            "Separate overlapping equipment symbols" => {
                "Разнесите перекрывающиеся обозначения оборудования"
            }
            "Route the wiring within the drawing area" => {
                "Разместите трассу проводок в поле чертежа и вне обозначений на концах"
            }
            "Route the wiring around equipment" => "Проложите трассу в обход оборудования",
            "Separate overlapping wiring lines" => "Разнесите совпадающие участки линий проводок",
            "Make room for wiring numbers above a horizontal segment" => {
                "Освободите место для номеров проводок над горизонтальным участком"
            }
            "Complete the drawing title block" => "Заполните основную надпись чертежа",
            "Wiring overview requires changes" => "Схема структуры требует исправлений",
            "Create wiring termination drawing" => "Создать схему подключения",
            "Create a wiring table and a connection drawing first" => {
                "Сначала добавьте редактируемую таблицу и схему соединений"
            }
            "External wiring termination drawing" => "Схема подключения внешних проводок",
            "Create equipment layout plan" => "Создать план расположения",
            "Scaled equipment layout plan" => "План расположения в масштабе",
            "Apply layout plan" => "Применить изменения плана",
            "Export layout plan PDF" => "Выпустить план расположения в PDF",
            "Equipment layout plan requires changes" => "План расположения требует исправлений",
            "Plan sheet settings" => "Настройки листа плана",
            "Layout plan preview" => "Предпросмотр плана расположения",
            "Building sections" => "Разрезы здания",
            "Building section" => "Разрез",
            "Building section preview" => "Предпросмотр разреза",
            "Section dimension ties" => "Размерные привязки на разрезе",
            "Add section dimension" => "Добавить размер на разрезе",
            "Duplicate section dimension" => "Дублировать размер на разрезе",
            "Section outline" => "Контур здания",
            "Horizontal distance" => "Горизонтальный размер",
            "Vertical distance" => "Вертикальный размер",
            "Finished floor elevation" => "Отметка чистого пола",
            "Additional finished floor" => "Дополнительный чистый пол",
            "Instrument" => "Прибор",
            "Left end" => "Левый конец",
            "Right end" => "Правый конец",
            "Sleeve center" => "Центр проходки",
            "First dimension reference" => "Первая точка привязки",
            "Second dimension reference" => "Вторая точка привязки",
            "Select dimension reference" => "Выберите точку или линию",
            "Dimension line offset (mm)" => "Смещение размерной линии (мм)",
            "Add two points or reference lines to the section" => {
                "Добавьте на разрез две точки или линии привязки"
            }
            "Choose an available first dimension reference" => {
                "Выберите доступную первую точку привязки"
            }
            "Choose an available second dimension reference" => {
                "Выберите доступную вторую точку привязки"
            }
            "The section dimension rounds to zero millimetres" => {
                "Размер на разрезе округляется до нуля миллиметров"
            }
            "Move the dimension line and number inside the section area" => {
                "Переместите размерную линию с числом в область разреза"
            }
            "Wiring penetrations in section" => "Проходки проводок на разрезе",
            "Add penetration from plan" => "Добавить проходку с плана",
            "Place a wall or floor sleeve on the plan first" => {
                "Сначала разместите на плане патрубок через стену или перекрытие"
            }
            "Sleeve outside diameter (m)" => "Наружный диаметр патрубка (м)",
            "Sleeve center elevation" => "Отметка оси патрубка",
            "Lower slab face elevation" => "Отметка низа перекрытия",
            "Upper slab face elevation" => "Отметка верха перекрытия",
            "Sleeve centered on the vertical wiring pass" => {
                "Патрубок по оси вертикальной проводки"
            }
            "Choose a matching penetration sleeve from the plan" => {
                "Выберите на плане патрубок соответствующего вида"
            }
            "Enter the sleeve diameter and valid elevations" => {
                "Укажите диаметр патрубка и допустимые отметки"
            }
            "The section plane does not pass through the sleeve" => {
                "Плоскость разреза не пересекает патрубок"
            }
            "The sleeve extends beyond the section limits" => "Патрубок выходит за пределы разреза",
            "Add building section" => "Добавить разрез",
            "Select building section" => "Выбрать разрез",
            "Duplicate building section" => "Дублировать разрез",
            "Remove building section" => "Удалить разрез",
            "Section label" => "Обозначение разреза",
            "Left end of cut" => "Левый конец секущей линии",
            "Right end of cut" => "Правый конец секущей линии",
            "Choose the cut end on the plan" => "Укажите конец секущей линии на плане",
            "Section coordinates are metres. Elevations use the same datum as the plan." => {
                "Координаты в метрах. Отметки отсчитываются от того же нуля, что и на плане."
            }
            "Lower section elevation" => "Нижняя граница разреза",
            "Upper section elevation" => "Верхняя граница разреза",
            "Building outlines in section" => "Контуры здания на разрезе",
            "Add section outline" => "Добавить контур разреза",
            "Remove outline" => "Удалить контур",
            "Distance along cut" => "Расстояние вдоль разреза",
            "Elevation" => "Высотная отметка",
            "Additional finished floors" => "Отметки других чистых полов",
            "Add finished floor" => "Добавить отметку пола",
            "Wiring elevations in section" => "Отметки прокладки проводок на разрезе",
            "Add wiring elevation" => "Добавить отметку проводки",
            "Wiring segment" => "Отрезок трассы",
            "Bottom of wiring run" => "Низ прокладки",
            "Top of wiring run" => "Верх прокладки",
            "Instruments in section" => "Приборы на разрезе",
            "Add section instrument" => "Добавить прибор на разрез",
            "Layout plan · sheet 1" => "План расположения · лист 1",
            "Choose distinct ends for the section cut" => "Задайте разные концы секущей линии",
            "Set the upper section elevation above the lower one" => {
                "Задайте верхнюю границу разреза выше нижней"
            }
            "Section label is already in use" => "Обозначение разреза уже используется",
            "Add the building outline in section" => "Добавьте контур здания на разрезе",
            "Correct repeated points on the section outline" => {
                "Исправьте совпадающие точки контура разреза"
            }
            "Cross at least one plan reference axis" => {
                "Секущая линия должна пересечь хотя бы одну координационную ось"
            }
            "Geometry is outside the section limits or sheet" => {
                "Геометрия выходит за границы разреза или листа"
            }
            "Duplicate finished floor elevation" => "Отметка чистого пола уже указана",
            "Choose a wiring segment intersected by the cut" => {
                "Выберите отрезок проводки, через который проходит разрез"
            }
            "Choose an instrument in the section view from the plan" => {
                "Выберите с плана прибор, попадающий в поле зрения разреза"
            }
            "Wiring segment is already shown on this section" => {
                "Отрезок проводки уже показан на разрезе"
            }
            "Instrument is already shown on this section" => "Прибор уже показан на разрезе",
            "Wiring construction and specification" => "Конструкции проводок и спецификация",
            "Layout mounting specification" => "Спецификация к чертежу расположения",
            "Layout specification preview" => "Предпросмотр спецификации к чертежу",
            "Add layout specification item" => "Добавить позицию спецификации",
            "Select specification item" => "Выбрать позицию спецификации",
            "Position in specification" => "Позиция в спецификации",
            "Quantity with unit" => "Количество с единицей измерения",
            "Place item on wiring route" => "Разместить позицию на трассе",
            "Remove specification item" => "Удалить позицию спецификации",
            "Duplicate construction placement" => "Дублировать размещение конструкции",
            "Remove construction placement" => "Удалить размещение конструкции",
            "Reset geometry for this type" => "Задать геометрию для выбранного вида",
            "Wiring duct" => "Короб проводок",
            "Cable tray or bridge" => "Кабельный лоток или мост",
            "Wall cable rack" => "Настенная кабельная конструкция",
            "Tube block" => "Трубный блок",
            "Wall penetration sleeve" => "Патрубок через стену",
            "Floor penetration sleeve" => "Патрубок сквозь перекрытие",
            "Wiring fastening assembly" => "Узел крепления проводок",
            "Installation product or material" => "Монтажное изделие или материал",
            "First wiring segment" => "Первый отрезок трассы",
            "Last wiring segment" => "Последний отрезок трассы",
            "Carrier width (m)" => "Ширина несущей конструкции (м)",
            "Wall side on cross-section" => "Сторона стены на поперечном разрезе",
            "Do not show wall support" => "Без изображения настенной опоры",
            "Wall thickness (m)" => "Толщина стены (м)",
            "Wall outline" => "Контур стены",
            "Wall segment" => "Отрезок контура стены",
            "Choose building outline" => "Выбрать контур здания",
            "Choose the wall segment crossed by the route" => {
                "Выберите отрезок стены, который пересекает трасса"
            }
            "Position from segment start" => "Расстояние от начала отрезка",
            "Complete the layout specification item" => {
                "Заполните позицию, наименование и количество в спецификации"
            }
            "Duplicate layout specification position" => "Позиция в спецификации уже используется",
            "Choose an item from the layout specification" => {
                "Выберите позицию из спецификации к чертежу"
            }
            "Choose existing route segments for the construction" => {
                "Выберите существующие отрезки трассы для конструкции"
            }
            "Correct the construction geometry for this item type" => {
                "Уточните геометрию для выбранного вида конструкции"
            }
            "Route segment is assigned to two carrier constructions" => {
                "Отрезок трассы отнесён к двум несущим конструкциям"
            }
            "Carrier branches and level changes" => "Ответвления и переходы по высоте",
            "Select carrier fitting" => "Выбрать обозначение",
            "Add carrier fitting" => "Добавить обозначение",
            "Place a carrier on the wiring route first" => {
                "Сначала разместите несущую конструкцию на трассе"
            }
            "Carrier branch" => "Ответвление",
            "Connection to a level outside the plan" => "Переход на отметку за пределами плана",
            "Level change within the plan" => "Смена отметки в пределах плана",
            "Carrier end" => "Конец несущей конструкции",
            "Branch arm" => "Ветвь",
            "Start of carrier" => "Начало конструкции",
            "End of carrier" => "Конец конструкции",
            "Leaves the plan" => "Уходит с плана",
            "Arrives on the plan" => "Приходит на план",
            "Elevation on this plan" => "Отметка на этом плане",
            "Elevation beyond this plan" => "Отметка за пределами плана",
            "Elevation before the change" => "Отметка до перехода",
            "Elevation after the change" => "Отметка после перехода",
            "Route segment" => "Отрезок трассы",
            "Distance from segment start" => "Расстояние от начала отрезка",
            "Duplicate carrier fitting" => "Дублировать обозначение",
            "Remove carrier fitting" => "Удалить обозначение",
            "Choose a carrier with valid geometry" => {
                "Выберите несущую конструкцию с корректной геометрией"
            }
            "Assign each carrier end to only one fitting" => {
                "Оставьте одно обозначение на каждом конце конструкции"
            }
            "Join three different carrier ends at one point" => {
                "Совместите три разных конца конструкций в одной точке"
            }
            "Give the arms enough space for the branch fitting" => {
                "Увеличьте длину ветвей или измените угол ответвления"
            }
            "Enter two distinct wiring elevations" => "Укажите две разные отметки прокладки",
            "Place the level change inside a segment of its carrier" => {
                "Поместите переход внутри отрезка несущей конструкции"
            }
            "Move the level change clear of the branch seams and other marks" => {
                "Отодвиньте переход от швов ответвления и других обозначений"
            }
            "Layout specification row does not fit on an A4 sheet" => {
                "Строка спецификации не помещается на листе А4"
            }
            "Unit mass, kg" => "Масса ед., кг",
            "Pos." => "Поз.",
            "Carriers and supports" => "Несущие и опорные конструкции",
            "Tube blocks" => "Трубные блоки",
            "Wall and floor penetrations" => "Конструкции проходов через стены и перекрытия",
            "Installation and fastening assemblies" => "Конструкции узлов установки и крепления",
            "Installation products and materials" => "Монтажные изделия и материалы",
            "Remove editable layout plan" => "Удалить редактируемый план",
            "Duplicate layout plan" => "Дублировать план",
            "Drawing scale" => "Масштаб",
            "Plan origin (m)" => "Начало координат плана (м)",
            "Finished floor elevation (m)" => "Отметка чистого пола (м)",
            "Add plan element" => "Добавить элемент плана",
            "Select plan element" => "Выбрать элемент плана",
            "Duplicate plan element" => "Дублировать элемент плана",
            "Building outline" => "Контур здания",
            "Closed outline" => "Замкнутый контур",
            "Reference axis" => "Координационная ось",
            "Axis designation" => "Обозначение оси",
            "Equipment from scene" => "Оборудование из сцены",
            "Equipment outline" => "Контур оборудования",
            "Automation position" => "Позиция автоматизации",
            "Position callout" => "Выноска позиции",
            "Pull box" => "Протяжная коробка",
            "Terminal box" => "Коробка с зажимами",
            "Link FSA instrument" => "Выбрать прибор ФСА",
            "No FSA link" => "Без привязки к прибору ФСА",
            "Label offset (mm)" => "Смещение подписи (мм)",
            "Wiring section" => "Участок проводок",
            "Wiring section address" => "Адрес участка проводок",
            "Dimension ties" => "Размерные привязки",
            "Select dimension tie" => "Выбрать размерную привязку",
            "Add dimension tie" => "Добавить размерную привязку",
            "Add a datum and an instrument, equipment outline or wiring run" => {
                "Добавьте ось или контур здания и прибор, оборудование либо участок проводок"
            }
            "Dimension datum" => "База привязки",
            "Dimension datum edge" => "Грань контура",
            "Dimensioned object" => "Привязываемый объект",
            "Equipment centre" => "Центр оборудования",
            "Plan point" => "Точка на плане",
            "Select attachment point" => "Точка привязки",
            "Dimension line shift along the datum (mm)" => {
                "Смещение размерной линии вдоль базы (мм)"
            }
            "Duplicate dimension tie" => "Дублировать размерную привязку",
            "Remove dimension tie" => "Удалить размерную привязку",
            "Select an existing axis or building edge" => {
                "Выберите существующую ось или грань здания"
            }
            "Select an existing point to dimension" => "Выберите существующую точку привязки",
            "The dimension datum must have two distinct points" => {
                "Задайте две разные точки базы привязки"
            }
            "The perpendicular meets the datum beyond its ends" => {
                "Перпендикуляр пересекает продолжение базы привязки"
            }
            "The measured point is on the datum to the nearest millimetre" => {
                "Точка привязки совпадает с базой с точностью до миллиметра"
            }
            "Move the dimension line and number inside the plan area" => {
                "Сместите размерную линию и число в рабочую область плана"
            }
            "Wiring labels on layout" => "Обозначение проводок на чертеже",
            "Wiring numbers" => "Номера проводок",
            "Addressed sections" => "Адресный способ",
            "Renumber addressed sections" => "Перенумеровать адресные участки",
            "Section number" => "Номер участка",
            "Address and quantity label offsets" => "Смещение адресной выноски и количества",
            "Section number label" => "Выноска с номером участка",
            "Vertical wiring pass" => "Вертикальный проход проводок",
            "Vertical pass start elevation" => "Отметка начала прохода",
            "Vertical pass end elevation" => "Отметка конца прохода",
            "Vertical pass label offsets" => "Смещение подписей прохода",
            "Vertical pass wiring label" => "Номера или количество проводок",
            "Enter elevations on opposite sides of the plan level" => {
                "Укажите отметки по разные стороны от уровня плана"
            }
            "This wiring run also has a horizontal section on the plan" => {
                "На плане уже есть горизонтальный участок этой проводки"
            }
            "Combine vertical wiring at the same location in one pass" => {
                "Объедините проводки в одной точке в один вертикальный проход"
            }
            "Correct the vertical pass on the layout drawing" => {
                "Исправьте вертикальный проход на чертеже расположения"
            }
            "Start quantity label" => "Количество в начале участка",
            "End quantity label" => "Количество в конце участка",
            "Addressed layout. Wiring numbers are given in the connection table." => {
                "Адресный способ. Номера проводок приведены в таблице соединений."
            }
            "Enter a positive section number without leading zeros" => {
                "Укажите положительный номер участка без ведущих нулей"
            }
            "Cover the addressed section with carrier constructions" => {
                "Укажите несущую конструкцию на всех отрезках адресного участка"
            }
            "Route through addressed sections" => "Путь по адресным участкам",
            "Single section from layout" => "Единственный участок с чертежа",
            "Order sections from the source to the destination" => {
                "Расположите участки по ходу проводки от источника до назначения"
            }
            "Add addressed section" => "Добавить адресный участок",
            "Set the order of addressed sections" => "Укажите порядок адресных участков",
            "Remove the separate external layout references or revise the addressed route" => {
                "Уберите отдельные ссылки на внешние чертежи или измените адресный путь"
            }
            "The selected section no longer carries this wiring run" => {
                "Выбранный участок больше не содержит эту проводку"
            }
            "Choose the section on the current drawing revision" => {
                "Выберите участок в текущей редакции чертежа"
            }
            "An addressed section occurs twice on the route" => {
                "Адресный участок дважды входит в путь"
            }
            "Include all addressed sections carrying this wiring run" => {
                "Добавьте все адресные участки с этой проводкой"
            }
            "Consecutive addressed sections on this drawing do not connect" => {
                "Соседние участки на одном чертеже не соединены"
            }
            "Confirm the current table revision on the layout drawing" => {
                "Подтвердите текущую редакцию таблицы на чертеже расположения"
            }
            "Correct the section numbering on the layout drawing" => {
                "Исправьте нумерацию участков на чертеже расположения"
            }
            "Wiring installation note" => "Указание по прокладке проводок",
            "Wiring callouts" => "Выноски по прокладке проводок",
            "Wiring callout" => "Выноска по прокладке",
            "Add wiring callout" => "Добавить выноску по прокладке",
            "Select wiring callout" => "Выбрать выноску по прокладке",
            "Duplicate wiring callout" => "Дублировать выноску",
            "Position along segment (‰)" => "Положение вдоль отрезка (‰)",
            "Callout shelf offset (mm)" => "Смещение полки (мм)",
            "Wiring slope" => "Уклон проводки",
            "Slope value" => "Величина уклона",
            "Toward segment start" => "К началу отрезка",
            "Toward segment end" => "К концу отрезка",
            "Select a valid segment for the wiring callout" => {
                "Выберите существующий отрезок для выноски"
            }
            "Enter the wiring callout instruction" => "Введите указание по прокладке для выноски",
            "Enter a positive slope as a ratio, decimal or percentage" => {
                "Введите положительный уклон отношением, дробью или процентом"
            }
            "Move the wiring callout shelf away from the route" => {
                "Отодвиньте полку выноски от трассы"
            }
            "Place the wiring callout inside the plan area" => "Разместите выноску в поле плана",
            "Separate overlapping wiring callouts" => {
                "Разнесите перекрывающиеся выноски по прокладке"
            }
            "Special tubing drawings" => "Специальные чертежи трубных проводок",
            "Tubing detail" => "Чертёж трубной проводки",
            "Add tubing drawing" => "Добавить чертёж трубной проводки",
            "Select tubing drawing" => "Выбрать чертёж трубной проводки",
            "Duplicate tubing drawing" => "Дублировать чертёж трубной проводки",
            "Tubing drawing preview" => "Предпросмотр чертежа трубной проводки",
            "Tubing nodes" => "Координаты узлов трубной проводки",
            "Tubing node" => "Узел трубной проводки",
            "Add tubing node" => "Добавить узел трубной проводки",
            "Tubing start node" => "Начальный узел проводки",
            "Tubing end node" => "Конечный узел проводки",
            "Tubing spans" => "Отрезки трубной проводки",
            "Add tubing span" => "Добавить отрезок трубной проводки",
            "Tubing components" => "Детали трубной проводки",
            "Impulse line from a restriction device" => "Импульсная линия от сужающего устройства",
            "Separate absolute or gauge pressure instrument" => {
                "Отдельный прибор абсолютного или избыточного давления"
            }
            "Pressure instrument" => "Прибор давления",
            "Differential-pressure valve arrangement" => "Арматура преобразователя перепада давления",
            "Enter the valve position and, for an integrated valve, the manifold position" => {
                "Укажите позицию арматуры. Для встроенной арматуры также укажите позицию блока"
            }
            "Valve function" => "Назначение арматуры",
            "Valve manifold" => "Вентильный блок",
            "Instrument isolating valve" => "Присоединительный кран",
            "Equalizing valve" => "Уравнительный кран",
            "Instrument chamber vent" => "Вентиляция камеры ППД",
            "Clean medium confirmed for chamber vents" => "Подтверждена чистая среда для вентиляции камер",
            "Clear valve arrangement" => "Очистить состав арматуры",
            "Set the valve arrangement in the plus line of Form 7" => "Задайте арматуру в плюсовой линии формы 7",
            "Enter a position for each valve or chamber vent" => "Укажите позицию каждого крана или устройства вентиляции",
            "Use distinct valve positions within each manifold" => "Задайте разные позиции арматуры внутри каждого блока",
            "Confirm a clean medium before using chamber vents for purging" => {
                "Подтвердите чистую среду для использования вентиляции камер при продувке"
            }
            "Measurement: isolation fully open, purge and equalizing closed" => {
                "Измерение — присоединительные краны полностью открыты, продувочные и уравнительный закрыты"
            }
            "Zero check: isolation and purge closed, equalizing open" => {
                "Проверка нуля — присоединительные и продувочные краны закрыты, уравнительный открыт"
            }
            "Purging: equalizing open" => "Продувка — уравнительный кран открыт",
            "Yes" => "Да",
            "No" => "Нет",
            "Absolute pressure instrument" => "Прибор абсолютного давления",
            "Gauge pressure instrument" => "Прибор избыточного давления",
            "Select the pressure instrument type" => "Выберите тип прибора давления",
            "Select the pressure instrument connection" => "Выберите подключение прибора давления",
            "Separate upstream pressure tap" => "Отдельный отбор перед сужающим устройством",
            "Branch of the differential plus line" => "Ответвление от плюсовой линии ППД",
            "Branch of another differential-pressure line" => "Ответвление от линии другого ППД",
            "Select a saved matching impulse line" => "Выберите сохранённую импульсную линию",
            "Save the matching impulse line for the other instrument first" => {
                "Сначала сохраните соответствующую импульсную линию другого ППД"
            }
            "Distance from restriction device" => "Расстояние от сужающего устройства",
            "Distance from restriction device (mm)" => "Расстояние от сужающего устройства, мм",
            "Check the source line and distance of the shared takeoff" => {
                "Проверьте исходную линию и расстояние до точки ответвления"
            }
            "Figure G.18 requires two connected differential-pressure instruments" => {
                "Для рисунка Г.18 нужны два связанных преобразователя перепада давления"
            }
            "Use the plus and minus lines of the same other instrument" => {
                "Выберите плюсовую и минусовую линии одного и того же другого ППД"
            }
            "Separate tap is in the upstream differential tapping section" => {
                "Отдельное отверстие находится перед СУ в сечении отбора перепада давления"
            }
            "Confirm the separate upstream tap in the differential tapping section" => {
                "Подтвердите отдельное отверстие перед СУ в сечении отбора перепада давления"
            }
            "Select a saved plus impulse line" => "Выберите сохранённую плюсовую линию",
            "Save the plus impulse line for this restriction device in Form 7 first" => {
                "Сначала сохраните плюсовую линию этого сужающего устройства в форме 7"
            }
            "Select the Form 7 plus line of the same restriction device" => {
                "Выберите в форме 7 плюсовую линию того же сужающего устройства"
            }
            "Gauge instrument in a pressurized enclosure" => {
                "Прибор избыточного давления в замкнутом помещении с поддувом"
            }
            "Atmospheric pressure measured at the instrument" => {
                "Атмосферное давление измеряется у прибора"
            }
            "Specify local atmospheric pressure measurement at the gauge instrument" => {
                "Укажите измерение атмосферного давления в месте установки прибора избыточного давления"
            }
            "Condensate vessel correction" => "Поправка на столб конденсата",
            "Condensate density (kg/m³)" => "Плотность конденсата (кг/м³)",
            "Vessel elevation minus instrument elevation (m)" => {
                "Отметка сосуда минус отметка прибора (м)"
            }
            "Local acceleration of gravity (m/s²)" => "Ускорение свободного падения (м/с²)",
            "Pressure calculation inputs" => "Исходные данные для пересчёта давления",
            "Instrument reading (Pa)" => "Показание прибора (Па)",
            "Atmospheric pressure (Pa)" => "Атмосферное давление (Па)",
            "Quasi-constant pressure" => "Условно-постоянное давление",
            "Standard pressure uncertainty (Pa)" => "Стандартная неопределённость давления (Па)",
            "Absolute pressure at the tap" => "Абсолютное давление в точке отбора",
            "Absolute pressure at the instrument" => "Абсолютное давление у прибора",
            "Condensate head correction" => "Поправка на столб конденсата",
            "Instrument reading uncertainty" => "Неопределённость показания прибора",
            "Atmospheric pressure uncertainty" => "Неопределённость атмосферного давления",
            "Enter a pressure reading or remove it from the drawing data" => {
                "Укажите показание прибора или удалите его из исходных данных"
            }
            "Enter atmospheric pressure to convert the gauge reading" => {
                "Укажите атмосферное давление для пересчёта показания прибора избыточного давления"
            }
            "Enter standard uncertainty for quasi-constant pressure" => {
                "Укажите стандартную неопределённость условно-постоянного давления"
            }
            "Enter condensate density, signed elevation difference and gravity" => {
                "Укажите плотность конденсата, разность отметок со знаком и ускорение свободного падения"
            }
            "Check the positive finite absolute pressure and condensate correction" => {
                "Проверьте, что абсолютное давление положительно, а давление и поправка конечны"
            }
            "Check the pressure instrument connection under GOST 8.586.5, 6.2.11" => {
                "Сверьте подключение прибора давления по ГОСТ 8.586.5, п. 6.2.11"
            }
            "Confirm the drawing of the absolute or gauge pressure instrument" => {
                "Подтвердите сверку чертежа прибора абсолютного или избыточного давления"
            }
            "kg/m³" => "кг/м³",
            "m/s²" => "м/с²",
            "Restriction device position" => "Позиция сужающего устройства",
            "Impulse line branch" => "Ветвь импульсной линии",
            "Impulse line inner diameter (mm)" => "Внутренний диаметр импульсной линии (мм)",
            "Impulse line inner diameter" => "Внутренний диаметр импульсной линии",
            "GOST 8.586.5 Appendix G figure" => "Рисунок приложения Г ГОСТ 8.586.5",
            "G." => "Г.",
            "Condensation or gas-bubble risk" => "Риск конденсации или образования пузырьков газа",
            "Clean dry gas" => "Чистый сухой газ",
            "Steam or condensable gas" => "Водяной пар или конденсирующийся газ",
            "Condensable gas" => "Конденсирующийся газ",
            "Clean wet gas" => "Чистый влажный газ",
            "Cold liquid" => "Холодная жидкость",
            "Very hot liquid" => "Очень горячая жидкость",
            "Two differential-pressure instruments" => "Два дифманометра",
            "Instrument above the pressure taps" => "ППД выше отбора давления",
            "Instrument below the pressure taps" => "ППД ниже отбора давления",
            "See the figure" => "Положение по рисунку",
            "Impulse line drain chamber" => "Отстойная камера импульсной линии",
            "Impulse line gas collection chamber" => "Газосборная камера импульсной линии",
            "Complete the impulse line data in Form 7" => {
                "Заполните сведения об импульсной линии в форме 7"
            }
            "Check the inner diameter under GOST 8.586.5, 6.2.9.3" => {
                "Проверьте внутренний диаметр по ГОСТ 8.586.5, п. 6.2.9.3"
            }
            "Provide a unique connected route between the pressure tap and instrument" => {
                "Задайте однозначную непрерывную трассу от отбора давления до прибора"
            }
            "The impulse line slope must exceed 1:12" => {
                "Уклон импульсной линии должен быть больше 1:12"
            }
            "Add a drain chamber at the low point of the impulse line" => {
                "Добавьте отстойную камеру в нижней точке импульсной линии"
            }
            "Add a gas collection chamber at the high point of the impulse line" => {
                "Добавьте газосборную камеру в верхней точке импульсной линии"
            }
            "Match the instrument elevation to the selected Appendix G figure" => {
                "Проверьте высоту установки ППД по выбранному рисунку приложения Г"
            }
            "Confirm the impulse drawing against the selected Appendix G figure" => {
                "Подтвердите сверку чертежа с выбранным рисунком приложения Г"
            }
            "Check the impulse drawing against the selected Appendix G figure" => {
                "Сверьте чертёж импульсной линии с выбранным рисунком приложения Г"
            }
            "Review the current impulse drawing after the source data changed" => {
                "Повторно проверьте чертёж импульсной линии после изменения исходных данных"
            }
            "Impulse line exceeds the recommended length of 16 m" => {
                "Длина импульсной линии превышает рекомендуемые 16 м"
            }
            "Impulse drawing reviewed" => "Чертёж импульсной линии проверен",
            "Impulse drawing review" => "Сверка чертежа импульсной линии",
            "Review the routing of both lines, insulation, valves and any vessels required by the scheme" => {
                "Сверьте прокладку обеих линий, теплоизоляцию, краны и сосуды, требуемые схемой"
            }
            "Apply layout plan before reviewing the impulse drawing" => {
                "Примените изменения плана перед сверкой чертежа импульсной линии"
            }
            "Impulse drawing review findings" => "Результат сверки импульсной линии",
            "Confirm impulse drawing" => "Подтвердить сверку импульсной линии",
            "Remove impulse drawing review" => "Снять подтверждение сверки импульсной линии",
            "Reviewed impulse drawing required" => "Требуется сверенный чертёж импульсной линии",
            "The two impulse lines must use the same device and Appendix G figure" => {
                "У обеих импульсных линий должны совпадать сужающее устройство и рисунок приложения Г"
            }
            "Enter one plus and one minus impulse line for the instrument" => {
                "Задайте одну плюсовую и одну минусовую импульсную линию для прибора"
            }
            "Variable tubing temperature" => "Температура трубной проводки может изменяться",
            "Thermal mounting drawing required" => {
                "Требуется чертёж с монтажными сведениями для переменной температуры"
            }
            "Thermal mounting data" => "Монтаж при переменной температуре",
            "Add thermal mounting data" => "Добавить монтажные сведения",
            "Remove thermal mounting data" => "Удалить монтажные сведения",
            "Use tubing components to place fixed and sliding supports" => {
                "Задайте неподвижные и подвижные крепления в разделе деталей трубной проводки"
            }
            "Tubing self-compensation section" => "Участок самокомпенсации",
            "Add self-compensation section" => "Добавить участок самокомпенсации",
            "Select tubing spans" => "Выбрать отрезки проводки",
            "Remove missing span" => "Исключить отсутствующий отрезок",
            "Tubing attachment method" => "Способ крепления проводки",
            "Calculated cold pull" => "Расчётный холодный натяг",
            "Add cold-pull schedule" => "Добавить холодный натяг по температурам",
            "Change cold-pull span" => "Изменить отрезок для холодного натяга",
            "Remove cold-pull schedule" => "Удалить сведения о холодном натяге",
            "Add temperature setting" => "Добавить расчётную температуру",
            "Ambient installation temperature (°C)" => "Наружная температура монтажа (°C)",
            "Cold pull (mm)" => "Холодный натяг (мм)",
            "Use positive millimetres for extension and negative millimetres for compression." => {
                "Положительный холодный натяг означает растяжение, отрицательный — сжатие."
            }
            "No unused tubing spans" => "Нет свободных отрезков трубной проводки",
            "Set value" => "Задать значение",
            "FS" => "НК",
            "SS" => "ПК",
            "SC" => "СК",
            "CP" => "ХН",
            "Check the supports, self-compensation and calculated cold pull on the drawing" => {
                "Сверьте места креплений, участки самокомпенсации и расчётный холодный натяг на чертеже"
            }
            "Enter mounting data for the variable-temperature tubing" => {
                "Добавьте монтажные сведения для трубной проводки с переменной температурой"
            }
            "Show the fixed tubing supports on the drawing" => {
                "Укажите места неподвижных креплений на чертеже"
            }
            "Show the sliding tubing supports on the drawing" => {
                "Укажите места подвижных креплений на чертеже"
            }
            "Add a tubing self-compensation section" => {
                "Добавьте участок самокомпенсации трубной проводки"
            }
            "Select a connected sequence of spans for the self-compensation section" => {
                "Выберите непрерывную цепочку отрезков для участка самокомпенсации"
            }
            "Specify the attachment method for the self-compensation section" => {
                "Укажите способ крепления на участке самокомпенсации"
            }
            "Add calculated cold-pull settings" => "Укажите расчётный холодный натяг",
            "Select an existing span on which to apply the cold pull" => {
                "Выберите существующий отрезок приложения холодного натяга"
            }
            "Enter calculated cold pull at two or more distinct ambient temperatures" => {
                "Укажите значения холодного натяга для двух или более разных наружных температур"
            }
            "Tubing specification" => "Спецификация трубной проводки",
            "Tubing specification defaults" => {
                "Для отрезков обозначение берётся из формы 7, для деталей — из их карточек. Здесь можно уточнить обозначение, наименование и примечание по позиции."
            }
            "Unused tubing position" => "Позиция отсутствует на чертеже",
            "Tube section" => "Отрезок трубы",
            "Enter a designation for the tubing specification position" => {
                "Укажите обозначение позиции спецификации трубной проводки"
            }
            "Use different positions for different tubing components" => {
                "Укажите разные позиции для разных деталей или отрезков трубной проводки"
            }
            "Remove the tubing specification entry or assign its position to an element" => {
                "Удалите строку спецификации или назначьте её позицию элементу"
            }
            "Fit the tubing specification entry within the sheet" => {
                "Уместите строку спецификации трубной проводки на листе"
            }
            "Add tubing component" => "Добавить деталь трубной проводки",
            "From node" => "От узла",
            "To node" => "До узла",
            "Tubing installation note" => "Указание по монтажу трубной проводки",
            "Tubing design pressure" => "Расчётное давление",
            "Tubing design pressure (MPa)" => "Расчётное давление трубной проводки (МПа)",
            "Tubing design pressure from form 7" => "Расчётное давление из формы 7",
            "Special tubing drawing required" => "Требуется специальный чертёж трубной проводки",
            "External special tubing drawing" => "Внешний специальный чертёж трубной проводки",
            "Link external tubing drawing" => "Связать внешний чертёж трубной проводки",
            "Review the current special tubing drawing" => {
                "Сверьте специальный чертёж трубной проводки повторно"
            }
            "Attach the special tubing drawing as an equipment layout document in this package" => {
                "Приложите специальный чертёж в этот комплект как чертёж расположения оборудования и проводок"
            }
            "Check the tubing number, dimensions and slopes on the selected sheet" => {
                "Сверьте номер трубной проводки, размеры и уклоны на выбранном листе"
            }
            "Tube elbow" => "Отвод",
            "Tube tee" => "Тройник",
            "Tube reducer" => "Переход",
            "Flange" => "Фланец",
            "Fixed tube support" => "Неподвижная опора",
            "Sliding tube support" => "Подвижная опора",
            "Instrumentation" => "Прибор КИП",
            "Other tube component" => "Другая деталь трубной проводки",
            "Select a tubing run from the plan wiring table" => {
                "Выберите трубную проводку из таблицы соединений плана"
            }
            "Enter a positive design pressure" => "Задайте положительное расчётное давление",
            "Select distinct terminal nodes at the ends of the tubing" => {
                "Выберите разные начальный и конечный узлы на концах проводки"
            }
            "Connect all tubing nodes to the same route" => {
                "Соедините все узлы трубной проводки в одну трассу"
            }
            "Choose two different tubing nodes with distinct projections" => {
                "Выберите два узла с различными точками на проекции"
            }
            "Remove the duplicate tubing span" => "Удалите повторяющийся отрезок проводки",
            "Enter a position for the tubing span" => "Укажите позицию отрезка проводки",
            "Enter the component node, position and designation" => {
                "Укажите узел, позицию и обозначение детали"
            }
            "Fit the tubing drawing and its annotations within the sheet" => {
                "Разместите трубную проводку и подписи в пределах листа"
            }
            "Wiring numbers on this section" => "Номера проводок на участке",
            "Select a wiring table" => "Выбрать таблицу проводок",
            "No wiring table" => "Без таблицы проводок",
            "Add technical note" => "Добавить техническое указание",
            "Add plan point" => "Добавить точку плана",
            "Place on plan" => "Указать точку на плане",
            "Point" => "Точка",
            "Add the building outline" => "Добавьте контур здания",
            "Add the building reference axes" => "Добавьте координационные оси здания",
            "Enter the finished floor elevation" => "Укажите отметку чистого пола",
            "Add equipment or instrumentation to the layout" => {
                "Добавьте оборудование или приборы на план"
            }
            "Scene equipment is missing" => "Оборудование отсутствует в сцене",
            "Scene equipment has no declared footprint" => {
                "Для оборудования в сцене не заданы габариты в плане"
            }
            "Correct the points of the layout element" => "Исправьте точки элемента плана",
            "Layout geometry is outside the scaled plan area" => {
                "Элемент выходит за пределы области плана в выбранном масштабе"
            }
            "A label exceeds the plan area" => "Подпись выходит за границу плана",
            "Duplicate building reference axis" => "Обозначение координационной оси повторяется",
            "Duplicate equipment position" => "Позиция оборудования повторяется",
            "Duplicate wiring section address" => "Адрес участка проводок повторяется",
            "Update the linked FSA position" => "Обновите обозначение связанной позиции ФСА",
            "Wiring number is missing or ambiguous in the table" => {
                "Номер проводки отсутствует или неоднозначен в таблице"
            }
            "Technical notes do not fit this sheet format" => {
                "Технические указания не помещаются на листе"
            }
            "Wiring connection drawing" => "Схема соединений внешних проводок",
            "Open connection drawing" => "Открыть схему соединений",
            "Confirm the current document revision" => "Подтвердить текущую редакцию документа",
            "Add equipment position" => "Добавить позицию оборудования",
            "Terminal block" => "Колодка зажимов",
            "Round connector" => "Круглый разъём",
            "Apply termination drawing" => "Применить изменения подключений",
            "Export termination drawing PDF" => "Выпустить схему подключения в PDF",
            "Termination drawing preview" => "Предпросмотр схемы подключения",
            "Remove termination drawing" => "Удалить схему подключения",
            "Wiring termination drawing requires changes" => {
                "Схема подключения требует исправлений"
            }
            "Select the connection drawing for the wiring references" => {
                "Выберите схему соединений для ссылок от проводок"
            }
            "Confirm the current connection drawing revision" => {
                "Подтвердите текущую редакцию схемы соединений"
            }
            "Complete the connection drawing before release" => {
                "Подготовьте схему соединений до выпуска"
            }
            "Use a connection drawing from the same wiring table or a current external wiring index" => {
                "Выберите схему соединений из этой же таблицы проводок или приложенную схему с актуальным индексом"
            }
            "Use a detailed connection drawing or a current external wiring index for tubing" => {
                "Для трубной проводки выберите схему с отдельными трассами или приложенную схему с актуальным индексом"
            }
            "Select the enclosure or installation drawing" => {
                "Выберите чертёж корпуса или установки"
            }
            "Confirm the current enclosure drawing revision" => {
                "Подтвердите редакцию чертежа корпуса"
            }
            "Complete the enclosure drawing before release" => {
                "Доведите чертёж корпуса до готовности к выпуску"
            }
            "Entry assignment has no matching wiring end" => {
                "Конец проводки для ввода больше не найден"
            }
            "Assign an entry or direct connection" => "Назначьте ввод или прямое подключение",
            "Select or enter an existing enclosure entry with a designation" => {
                "Выберите или укажите обозначение существующего ввода корпуса"
            }
            "Entry and wiring media must match" => "Вид ввода должен соответствовать виду проводки",
            "Use the same symbol for this enclosure entry" => {
                "Используйте одно УГО для этого ввода"
            }
            "Enclosure entries" => "Вводы корпуса",
            "Add enclosure drawing" => "Связать чертёж корпуса",
            "Open enclosure drawing" => "Открыть чертёж корпуса",
            "Add a cabinet or installation drawing to the working package" => {
                "Добавьте в комплект чертёж шкафа или установки"
            }
            "Remove enclosure" => "Убрать связь с корпусом",
            "Add wiring entry assignment" => "Добавить подключение проводки",
            "Direct connection" => "Прямое подключение",
            "Select entry" => "Выбрать ввод",
            "Marked entry" => "Обозначенный ввод",
            "Entry designation" => "Обозначение ввода",
            "Feedthrough insulator" => "Проходной изолятор",
            "Hermetic feedthrough" => "Гермоввод",
            "Cable gland" => "Сальник",
            "Tube passage" => "Трубный ввод",
            "No unique matching conductor on the connection drawing" => {
                "На схеме соединений нет однозначного соответствия жилы или трубы"
            }
            "Select equipment to show on the termination drawing" => {
                "Выберите оборудование для схемы подключения"
            }
            "Equipment position is missing from the wiring table" => {
                "Позиция оборудования отсутствует в таблице проводок"
            }
            "Add the termination contacts to the wiring table" => {
                "Укажите выводы в таблице проводок"
            }
            "Split this termination drawing into several documents" => {
                "Разделите эту схему подключения на несколько документов"
            }
            "Wiring labels do not fit this sheet format" => {
                "Обозначения проводок не помещаются на листе этого формата"
            }
            "Repeated instances of the same equipment contact" => {
                "Повторные изображения одного и того же вывода оборудования"
            }
            "Remove editable wiring table" => "Удалить редактируемую таблицу",
            "Add wiring run" => "Добавить проводку",
            "Duplicate run" => "Дублировать проводку",
            "Remove run" => "Удалить проводку",
            "Wiring number" => "Номер кабеля, жгута, трубы",
            "Electrical wiring" => "Электрическая проводка",
            "Tubing" => "Трубная проводка",
            "Direction" => "Направление",
            "From" => "Откуда",
            "To" => "Куда",
            "Routing on layout drawings" => "Направление по чертежам расположения",
            "Cable or wire" => "Кабель, провод",
            "Type, core count and cross section" => "Марка, число жил, сечение",
            "Length, m" => "Длина, м",
            "Design" => "Проектная",
            "Actual length" => "Фактическая",
            "Design cable length (m)" => "Проектная длина кабеля, м",
            "Tube" => "Труба",
            "Cable" => "Кабель",
            "Type and diameter" => "Марка, диаметр",
            "Tube type and diameter" => "Марка, диаметр и стенка трубы",
            "Tube length (m)" => "Длина трубы, м",
            "Measuring circuit" => "Измерительная цепь",
            "Installation drawing reference" => "Чертёж установки",
            "Cable or harness number" => "Номер кабеля, жгута",
            "Conductor" => "Проводник",
            "Terminal" => "Вывод",
            "Connection address" => "Адрес связи",
            "Equipment position" => "Позиция оборудования",
            "Equipment name" => "Наименование оборудования",
            "Add conductor" => "Добавить проводник или трубку",
            "Duplicate designation" => "Обозначение повторяется",
            "A tubing run has electrical cable fields" => {
                "В трубной проводке заполнены данные электрического кабеля"
            }
            "Different names for the same equipment position" => {
                "Одной позиции оборудования присвоены разные наименования"
            }
            "Elements and technical requirements exceed the first sheet" => {
                "Перечень элементов и технические требования не помещаются на первом листе"
            }
            "Complete the field" => "Заполните поле",
            "Row" => "Строка",
            "Wiring signal is unavailable" => "Сигнал ФСА недоступен",
            "FSA signal changed. Review the planned contacts" => {
                "Сигнал ФСА изменился. Сверьте проектные контакты"
            }
            "No wiring segments in current document revisions" => {
                "В действующих редакциях отсутствуют участки проводки"
            }
            "One or more planned contacts are missing from the wiring data" => {
                "В данных проводки отсутствует один или несколько проектных контактов"
            }
            "Different conductors join the same contacts" => {
                "Одни и те же контакты соединены разными проводниками"
            }
            "The wiring path has a branch or open end" => "В трассе есть ответвление или разрыв",
            "The wiring connection contains a closed loop" => {
                "Соединение содержит замкнутый контур проводки"
            }
            "The wiring path includes disconnected segments" => {
                "В CSV есть участки, отделённые от трассы"
            }
            "Package documents" => "Документы комплекта",
            "Add package document" => "Добавить документ",
            "Linked to selected FSA position" => "Связанные с выбранной позицией ФСА",
            "Apply document details" => "Применить реквизиты документа",
            "Attach document file" => "Прикрепить файл документа",
            "Replace document file" => "Заменить файл новой редакцией",
            "Save attachment copy" => "Сохранить копию вложения",
            "New revision" => "Новая редакция",
            "References to FSA positions" => "Ссылки на позиции ФСА",
            "Edit reference" => "Изменить ссылку",
            "Attach CSV position index" => "Подключить CSV позиций",
            "Position index needs updating" => "Обновите CSV позиций для этой редакции",
            "Match and recheck indexed positions" => "Сопоставить и перепроверить позиции",
            "Remove position index" => "Отключить CSV позиций",
            "Choose position from CSV" => "Выбрать позицию из CSV",
            "CSV line" => "Строка CSV",
            "CSV lines" => "Строки CSV",
            "Link indexed position" => "Свяжите позицию из CSV с ФСА",
            "Reference absent from position index" => "Ссылка отсутствует в CSV позиций",
            "Choose a sheet for the indexed position" => "Уточните лист позиции из CSV",
            "FSA position" => "Позиция ФСА",
            "Position in document" => "Позиция в документе",
            "Link position" => "Связать позиции",
            "Show on FSA" => "Показать на ФСА",
            "Recheck reference" => "Подтвердить ссылку повторно",
            "Remove reference" => "Удалить ссылку",
            "Remove package document" => "Удалить документ из комплекта",
            "Confirm removal" => "Подтвердить удаление",
            "Package checks" => "Проверка комплектности",
            "Package checks passed" => "Комплект прошёл проверки",
            "Save draft package" => "Сохранить черновой комплект",
            "Export working package" => "Выпустить рабочий комплект",
            "Package saved" => "Комплект сохранён",
            "Set the package designation and required documents" => {
                "Укажите обозначение комплекта, ТЗ и обязательные документы"
            }
            "Missing required document" => "Отсутствует обязательный документ",
            "No document file" => "Файл документа отсутствует",
            "No FSA sheets selected" => "Выберите листы ФСА",
            "Sheet unavailable" => "Лист недоступен",
            "Sheet used in several documents" => "Лист включён в несколько документов",
            "Sheet designation differs from the document" => {
                "Обозначение листа отличается от обозначения документа"
            }
            "Title block details missing" => "Заполните основную надпись",
            "FSA position unavailable" => "Позиция ФСА недоступна",
            "FSA position changed" => "Позиция ФСА изменилась",
            "Apply title block details" => "Применить реквизиты листа",
            "Choose multiple sheets" => "Выбрать несколько листов",
            "Print preview" => "Предпросмотр печати",
            "Close print preview" => "Закрыть предпросмотр",
            "Save draft PDF" => "Сохранить черновой PDF",
            "Save release PDF" => "Выпустить PDF",
            "Save FSA PDF" => "Сохранить листы ФСА в PDF",
            "PDF saved" => "PDF сохранён",
            "PDF language" => "Язык PDF",
            "Russian" => "Русский",
            "English" => "Английский",
            "Paper format" => "Формат",
            "Document designation" => "Обозначение документа",
            "Construction object" => "Объект строительства",
            "Sheet title" => "Наименование листа",
            "Design organization" => "Проектная организация",
            "Design stage" => "Стадия",
            "Sheets total" => "Листов",
            "Automation diagrams" => "Схемы автоматизации",
            "Draft sheet" => "Черновик",
            "Draft · symbols reduced to fit this sheet" => {
                "Черновик · УГО уменьшены по формату листа"
            }
            "Drawing exceeds the sheet at standard symbol size" => {
                "Схема с нормативными размерами УГО не помещается на листе"
            }
            "Required" => "Требуется",
            "Available" => "Доступно",
            "Use a larger sheet, for example" => "Выберите больший формат, например",
            "Split the drawing into sheets" => "Разделите схему на листы",
            "Revision details" => "Изменения",
            "Add revision" => "Добавить изменение",
            "Remove revision" => "Удалить изменение",
            "Rev." => "Изм.",
            "Areas" => "Кол. уч.",
            "Doc. No." => "№ док.",
            "Sign." => "Подп.",
            "Date" => "Дата",
            "Developed by" => "Разраб.",
            "Verified by" => "Проверил",
            "Standards review" => "Н. контр.",
            "Approved by" => "Утв.",
            "Engineer checks" => "Ручная проверка инженером",
            "Equipment and process connections" => "Оборудование и технологические коммуникации",
            "Instrument symbols and designations" => "УГО и обозначения приборов",
            "Signal lines and breaks" => "Линии сигналов и разрывы",
            "Awaiting review" => "Ожидает проверки",
            "Review needs updating" => "Требуется повторная проверка",
            "Checked by engineer" => "Проверено инженером",
            "Not applicable" => "Неприменимо",
            "Reviewer name" => "Имя проверяющего",
            "Review note or reason for non-applicability" => {
                "Замечание или обоснование неприменимости"
            }
            "Mark as checked" => "Отметить как проверенное",
            "Clear check" => "Снять отметку",
            "No findings from automatic checks" => "Автоматическая проверка не нашла замечаний",
            "Findings blocking release" => "Замечания, блокирующие выпуск",
            "Missing signal continuation" => "Не указано продолжение сигнала",
            "Continuation target has no matching signal" => {
                "На целевом листе нет соответствующего сигнала"
            }
            "Continuation number or return link differs" => {
                "Номер продолжения или обратная ссылка не совпадают"
            }
            "Diagram symbols overlap" => "Обозначения перекрываются",
            "Signal crosses another instrument symbol" => {
                "Линия сигнала пересекает обозначение другого прибора"
            }
            "Signal crosses an instrument label or actuator stem" => {
                "Линия сигнала пересекает подпись прибора или шток привода"
            }
            "Specify the measured quantity in the circuit designation" => {
                "Укажите измеряемую величину в обозначении контура"
            }
            "Use the circuit’s measured quantity as the first letter" => {
                "Первая буква прибора должна соответствовать величине контура"
            }
            "Use Z instead of S for an SIS instrument" => {
                "Замените S на Z в обозначении прибора ПАЗ"
            }
            "Add the Z modifier for this SIS instrument" => {
                "Укажите признак Z в обозначении прибора ПАЗ"
            }
            "Enter a circuit number and uppercase letters, or a quantity code and index" => {
                "Укажите номер контура и прописную букву либо код величины и номер"
            }
            "Start the position with this circuit number" => {
                "Начните позицию с номера этого контура"
            }
            "Start the position with this measured quantity" => {
                "Начните позицию с кода этой измеряемой величины"
            }
            "Check the letter suffixes in this signal direction" => {
                "Проверьте порядок букв в направлении сигнала"
            }
            "Signal has a zero-length segment" => "У сигнала есть отрезок нулевой длины",
            "Unit" => "Единица измерения",
            "Functions" => "Функции",
            "Unbound" => "Без привязки",
            "Duplicate" => "Дублировать",
            "Delete…" => "Удалить…",
            "Confirm deletion" => "Подтвердить удаление",
            "Actuator" => "Исполнительный механизм",
            "New composed circuit" => "Новый составной контур",
            "Add instrument" => "Добавить прибор",
            "Add signal line" => "Добавить линию связи",
            "Circuit function" => "Функция контура",
            "Standalone instrument" => "Одиночный прибор",
            "Instrument designation" => "Обозначение прибора",
            "Instrument position" => "Позиция прибора",
            "Electrical position" => "Позиция электроаппарата",
            "Electric bell" => "Электрический звонок",
            "Electric siren" => "Электрическая сирена",
            "Signal lamp" => "Сигнальная лампа",
            "Light annunciator" => "Световое табло",
            "Electric motor" => "Электродвигатель",
            "Enter an electrical apparatus position using the appropriate code" => {
                "Укажите позицию электроаппарата с подходящим буквенным кодом"
            }
            "Move the electrical apparatus position clear of other symbols" => {
                "Устраните наложение позиционного обозначения электроаппарата"
            }
            "Instrument placement" => "Размещение прибора",
            "Local instruments" => "Приборы местные",
            "On equipment" => "На аппарате",
            "On drawing equipment" => "На оборудовании ФСА",
            "On regulating valve" => "На регулирующем клапане ФСА",
            "In drawing line" => "В линии ФСА",
            "Drawing equipment" => "Оборудование ФСА",
            "Drawing line" => "Линия ФСА",
            "Position along line" => "Положение вдоль линии",
            "Drawing technology" => "Технологическая часть ФСА",
            "Add drawing equipment" => "Добавить оборудование ФСА",
            "Add drawing line" => "Добавить линию ФСА",
            "Apparatus" => "Аппарат",
            "Vessel" => "Ёмкость",
            "Shutoff valve" => "Клапан запорный проходной",
            "Angle shutoff valve" => "Клапан запорный угловой",
            "Three-way valve" => "Клапан трёхходовой",
            "Regulating valve" => "Клапан регулирующий проходной",
            "Angle regulating valve" => "Клапан регулирующий угловой",
            "Check valve" => "Клапан обратный проходной",
            "Angle check valve" => "Клапан обратный угловой",
            "Gate valve" => "Задвижка",
            "Butterfly valve" => "Затвор поворотный",
            "Plug valve" => "Кран проходной",
            "Angle plug valve" => "Кран угловой",
            "Three-way plug valve" => "Кран трёхходовой",
            "Three-way plug valve · T port" => "Кран трёхходовой с Т-образной пробкой",
            "Three-way plug valve · L port" => "Кран трёхходовой с L-образной пробкой",
            "Fixed-displacement hydraulic pump" => "Нерегулируемый гидронасос",
            "Reversible fixed-displacement hydraulic pump" => {
                "Нерегулируемый реверсивный гидронасос"
            }
            "Variable-displacement hydraulic pump" => "Регулируемый гидронасос",
            "Reversible variable-displacement hydraulic pump" => {
                "Регулируемый реверсивный гидронасос"
            }
            "Compressor · general symbol" => "Компрессор · общее обозначение",
            "Centrifugal pump" => "Насос центробежный",
            "Jet pump · general symbol" => "Насос струйный · общее обозначение",
            "Centrifugal fan" => "Вентилятор центробежный",
            "Axial fan" => "Вентилятор осевой",
            "Connection side" => "Сторона подключения",
            "Connection sides follow the orientation of the symbol" => {
                "Стороны подключения поворачиваются вместе с УГО"
            }
            "Symbol rotation on this sheet" => "Поворот УГО на этом листе",
            "Scene valve symbol" => "УГО клапана на ФСА",
            "Default diagram symbol" => "Обозначение по умолчанию",
            "Swap displayed inlet and outlet" => "Поменять местами вход и выход на схеме",
            "Pipeline" => "Трубопровод",
            "Gas duct" => "Газоход",
            "Air duct" => "Воздуховод",
            "Line start" => "Начало линии",
            "Line end" => "Конец линии",
            "Process equipment representation" => "Представление технологического оборудования",
            "Use a process table" => "Заменить технологическое изображение таблицей",
            "For sheets with few control points (GOST 21.408-2013, 5.3.6.6)" => {
                "Для листов с небольшим числом точек контроля и управления (ГОСТ 21.408-2013, 5.3.6.6)"
            }
            "Process equipment and lines" => "Оборудование и коммуникации",
            "Choose the table columns" => "Настроить графы таблицы",
            "Columns from the sheet instruments" => "Графы по приборам на листе",
            "Column name" => "Название графы",
            "Move column left" => "Переместить графу влево",
            "Move column right" => "Переместить графу вправо",
            "Remove table column" => "Удалить графу",
            "Add table column" => "Добавить графу",
            "No process table columns" => "Таблица оборудования без граф",
            "Process table column target unavailable" => "Объект графы таблицы недоступен",
            "Add the instrument target to the process table" => {
                "Добавьте место установки прибора в таблицу"
            }
            "Inlet port" => "Входной порт",
            "Process line port unavailable" => "Порт технологической линии недоступен",
            "Start the line at an outlet and end it at an inlet" => {
                "Подключите начало линии к выходному порту, а конец — к входному"
            }
            "Process line crosses equipment" => "Технологическая линия пересекает оборудование",
            "Drawing equipment on this sheet" => "Оборудование ФСА на этом листе",
            "Select equipment for this sheet" => "Выбрать оборудование для этого листа",
            "Manual equipment position" => "Задать координаты оборудования",
            "Line waypoints on this sheet" => "Точки трассы линии на этом листе",
            "Remove waypoint" => "Удалить точку трассы",
            "Add waypoint" => "Добавить точку трассы",
            "In process line" => "В коммуникации",
            "Cabinet" => "Шкаф",
            "Panel" => "Щит или пульт",
            "Mounting reference" => "Позиция места установки",
            "Measured quantity" => "Измеряемая величина",
            "Analysis" => "Анализ",
            "Flame" => "Пламя, горение",
            "Reserved letter" => "Резервная буква",
            "Voltage" => "Напряжение",
            "Flow" => "Расход",
            "Manual action" => "Ручное воздействие",
            "Current" => "Ток",
            "Power" => "Мощность",
            "Level" => "Уровень",
            "Pressure or vacuum" => "Давление, вакуум",
            "Radioactivity" => "Радиоактивность",
            "Speed or frequency" => "Скорость, частота",
            "Temperature" => "Температура",
            "Multiple dissimilar quantities" => "Несколько разнородных величин",
            "Vibration" => "Вибрация",
            "Weight, force or mass" => "Вес, сила, масса",
            "Non-recommended reserved letter" => "Нерекомендуемая резервная буква",
            "Event or state" => "Событие, состояние",
            "Size, position or displacement" => "Размер, положение, перемещение",
            "Quantity modifier" => "Уточнение величины",
            "Instrument attributes" => "Признаки прибора",
            "No limit mark" => "Без обозначения предела",
            "Designation explanation" => "Расшифровка обозначения",
            "Move the designation note clear of other instruments" => {
                "Освободите место для расшифровки обозначения"
            }
            "Simplified circuit designation" => "Обозначение контура на упрощённой ФСА",
            "Analyzer details" => "Характеристики анализатора",
            "Analyzer type" => "Тип анализатора",
            "Analyzed quantity" => "Анализируемая величина",
            "Analyzer measurement range" => "Диапазон измерений анализатора",
            "Simulation tag" => "Тег симуляции",
            "PLC symbol" => "Переменная ПЛК",
            "Signal source" => "Источник сигнала",
            "Signal target" => "Приёмник сигнала",
            "Panel instrument" => "Щитовой прибор",
            "Digital block" => "Цифровой блок",
            "Binary logic block" => "Блок бинарной логики",
            "Signal processing" => "Обработка сигнала",
            "Sum signals" => "Суммирование",
            "Arithmetic mean" => "Среднее арифметическое",
            "Subtract signals" => "Вычитание",
            "Multiply signals" => "Умножение",
            "Divide signals" => "Деление",
            "Raise to a power" => "Возведение в степень",
            "Extract a root" => "Извлечение корня",
            "Proportional signal" => "Пропорциональное преобразование",
            "Reverse proportional signal" => "Преобразование с отрицательным коэффициентом",
            "Integrate signal" => "Интегрирование",
            "Differentiate signal" => "Дифференцирование",
            "Nonlinear input function" => "Нелинейная функция входа",
            "Time function" => "Функция времени",
            "Convert signal type" => "Преобразование типа сигнала",
            "Select highest signal" => "Выбор наибольшего сигнала",
            "Select middle signal" => "Выбор среднего сигнала",
            "Select lowest signal" => "Выбор наименьшего сигнала",
            "Clamp upper signal value" => "Ограничение верхнего значения",
            "Clamp lower signal value" => "Ограничение нижнего значения",
            "Increase signal" => "Увеличение сигнала",
            "Decrease signal" => "Уменьшение сигнала",
            "Limit signal rate of change" => "Ограничение скорости изменения",
            "Monitor high signal level" => "Контроль высокого уровня сигнала",
            "Monitor low signal level" => "Контроль низкого уровня сигнала",
            "Monitor high and low signal levels" => "Контроль высокого и низкого уровней",
            "Analog signal notation" => "Обозначение аналогового сигнала",
            "Binary signal notation" => "Обозначение двоичного сигнала",
            "Switch between signals" => "Переключение сигналов",
            "Analog" => "Аналоговый",
            "Hydraulic" => "Гидравлический",
            "Binary" => "Двоичный",
            "Digital" => "Цифровой",
            "Electromagnetic" => "Электромагнитный",
            "Frequency" => "Частота",
            "Resistance" => "Сопротивление",
            "General notation" => "Общее обозначение",
            "Input signal" => "Входной сигнал",
            "Output signal" => "Выходной сигнал",
            "Input signal type" => "Тип входного сигнала",
            "Output signal type" => "Тип выходного сигнала",
            "Select different input and output signal types" => {
                "Типы входного и выходного сигналов должны различаться"
            }
            "Numeric exponent" => "Числовой показатель степени",
            "Square root" => "Квадратный корень",
            "Symbolic root order" => "Корень степени n",
            "Numeric root order" => "Числовая степень корня",
            "Graphical limit symbol" => "Графическое обозначение ограничения",
            "Function formula or description" => "Формула или описание функции",
            "Processing annotation note" => "Примечание к операции",
            "Enter a formula or description for the processing function" => {
                "Укажите формулу или описание операции"
            }
            "Clear the signal-processing annotation" => "Освободите место для обозначения операции",
            "Separate the instrument group frames" => "Устраните наложение рамок групп приборов",
            "Move the group below the local instruments" => {
                "Разместите группу ниже местных приборов"
            }
            "Binary logic function" => "Функция бинарной логики",
            "OR with input count condition" => "OR с условием по числу истинных входов",
            "Simple memory" => "Простая память",
            "Set-dominant memory" => "Память с приоритетом установки",
            "Reset-dominant memory" => "Память с приоритетом сброса",
            "Fixed pulse duration" => "Фиксированная длительность импульса",
            "Switch-off delay" => "Задержка отключения",
            "Switch-on delay" => "Задержка включения",
            "Variable pulse duration" => "Переменная длительность импульса",
            "Number of logic inputs" => "Число логических входов",
            "Number of true inputs" => "Число истинных входов",
            "Duration in seconds" => "Длительность, с",
            "Select logic terminal" => "Выбрать вывод логического блока",
            "Logic terminal unavailable" => "Вывод логического блока недоступен",
            "Clear logic terminal" => "Убрать привязку к выводу",
            "Choose the correct logic terminal" => "Выберите допустимый вывод логического блока",
            "Connect the required logic input" => "Подключите обязательный логический вход",
            "Logic input has multiple sources" => "У логического входа несколько источников",
            "Route logic inputs from the left and outputs to the right" => {
                "Подведите связь к логическому входу слева или выведите её из выхода вправо"
            }
            "Field safety device" => "Местный прибор ПАЗ",
            "Panel safety device" => "Щитовой прибор ПАЗ",
            "Safety-only enclosure" => "Шкаф, стойка или статив только для ПАЗ",
            "Safety-only cabinet" => "Шкаф только для ПАЗ",
            "Safety-only rack" => "Стойка только для ПАЗ",
            "Safety-only instrument stand" => "Статив только для ПАЗ",
            "Omit diamond inside the safety enclosure" => "Без ромба внутри группы ПАЗ",
            "Set quantity modifier Z for the panel safety device" => {
                "Укажите дополнительную букву Z у щитового прибора ПАЗ"
            }
            "Actuator · fail open" => "Привод · открывает при отказе",
            "Symbol outline" => "Форма обозначения",
            "Standard outline" => "Основная",
            "Square" => "Квадрат",
            "Rectangle" => "Прямоугольник",
            "Diamond inside square" => "Ромб внутри квадрата",
            "Diamond inside rectangle" => "Ромб внутри прямоугольника",
            "Additional manual drive" => "Дополнительный ручной привод",
            "Mounting equipment" => "Оборудование установки",
            "Mounting side" => "Сторона установки",
            "Top" => "Сверху",
            "Right" => "Справа",
            "Bottom" => "Снизу",
            "Left" => "Слева",
            "Choose mounting target" => "Выберите место установки",
            "Process connection" => "Технологическая коммуникация",
            "Position along side" => "Положение вдоль стороны",
            "Position along pipe" => "Положение по трассе",
            "Instrument locating the simplified loop" => {
                "Прибор, определяющий положение контура на упрощённом листе"
            }
            "Choose mounting equipment or pipe" => "Выберите оборудование или трубу для установки",
            "Mounting target unavailable on this sheet" => {
                "Место установки недоступно на этом листе"
            }
            "No straight pipe segment fits the symbol" => {
                "Для УГО нет достаточно длинного прямого участка трубы"
            }
            "Choose the instrument locating the simplified loop" => {
                "Выберите прибор, определяющий положение контура на упрощённом листе"
            }
            "Position follows process mounting" => "Положение определяется местом установки",
            "Actuator · fail closed" => "Привод · закрывает при отказе",
            "Actuator · fail in place" => "Привод · сохраняет положение при отказе",
            "Regulating element" => "Регулирующий орган",
            "Impulse line" => "Импульсная линия",
            "Electrical signal" => "Электрический сигнал",
            "Intrinsically safe electrical signal" => "Искробезопасный электрический сигнал",
            "System network" => "Внутрисистемная связь",
            "Optical fiber" => "Волоконно-оптическая связь",
            "Wireless signal" => "Беспроводная связь",
            "Auxiliary lines" => "Вспомогательные линии",
            "Add auxiliary line" => "Добавить вспомогательную линию",
            "Connected symbol" => "Связанное обозначение",
            "Electrical supply line" => "Линия питания электроэнергией",
            "Compressed air supply line" => "Линия питания сжатым воздухом",
            "Atmospheric exhaust" => "Сброс воздуха в атмосферу",
            "Protective connections" => "Защитные соединения",
            "Add protective connection" => "Добавить защитное соединение",
            "Delete protective connection" => "Удалить защитное соединение",
            "Protective conductor to enclosure" => "Защитный проводник к корпусу",
            "Protective cable core to enclosure" => "Нулевая защитная жила к корпусу",
            "Bond to cable or protective tube" => "Соединение с кабелем или защитной трубой",
            "Chassis connection mark" => "Соединение с корпусом (массой)",
            "Protective connection designation" => "Обозначение защитного соединения",
            "Protective core designation" => "Обозначение защитной жилы",
            "Cable armour" => "Броня кабеля",
            "Cable sheath" => "Оболочка кабеля",
            "Protective tube" => "Защитная труба",
            "Bond position along wiring" => "Место присоединения по длине линии",
            "Add protective route bend" => "Добавить изгиб защитного проводника",
            "Hatched chassis mark" => "Корпус с наклонными штрихами",
            "Solid chassis bar" => "Корпус с толстой линией",
            "Choose equipment shown on this wiring drawing" => {
                "Выберите оборудование, показанное на схеме соединений"
            }
            "Choose a cable shown on this wiring drawing" => {
                "Выберите кабель, показанный на схеме соединений"
            }
            "Choose a core of the cable connected to this equipment" => {
                "Выберите жилу кабеля, подключённого к этому оборудованию"
            }
            "The wiring drawing has no connections" => "На схеме нет соединений",
            "External wiring connections diagram" => "Схема соединений внешних проводок",
            "Create wiring connections diagram" => "Создать схему внешних соединений",
            "Apply wiring connections diagram" => "Применить схему внешних соединений",
            "Export wiring connections PDF" => "Экспорт схемы соединений в PDF",
            "Wiring connections diagram requires changes" => "Схема соединений требует исправлений",
            "Wiring connections preview" => "Предварительный просмотр схемы соединений",
            "Remove editable wiring connections diagram" => {
                "Удалить редактируемую схему соединений"
            }
            "Individual wiring routes" => "Трассы отдельных проводок",
            "Make room for the wiring number and specifications" => {
                "Освободите место для номера и характеристик проводки"
            }
            "Number tubing with a leading zero" => "Укажите номер трубной проводки с ведущим нулём",
            "Primary instruments · Form 5" => "Первичные приборы · форма 5",
            "Parameter and tapping point" => "Наименование параметра и место отбора импульса",
            "Tubing category" => "Категория трубной проводки",
            "Position in the equipment specification" => {
                "Позиционное обозначение по спецификации оборудования, изделий и материалов"
            }
            "Select a primary instrument above" => "Выберите позицию первичного прибора выше",
            "Complete Form 5 for the primary instrument" => {
                "Заполните форму 5 для первичного прибора"
            }
            "Remove Form 5 data for a missing primary instrument" => {
                "Удалить данные формы 5 для отсутствующего первичного прибора"
            }
            "Use a larger sheet for Form 5" => "Выберите больший формат листа для формы 5",
            "Shorten the text or use a larger sheet for Form 5" => {
                "Сократите текст или увеличьте формат листа для формы 5"
            }
            "Place the primary instrument below its Form 5 column" => {
                "Разместите первичный прибор под его графой формы 5"
            }
            "Select the FSA documents for the wiring instructions" => {
                "Добавьте ссылки на ФСА в технические требования"
            }
            "Check the linked FSA document and its revision" => {
                "Проверьте связанную ФСА и её редакцию"
            }
            "Specify protective earthing and neutral bonding requirements" => {
                "Заполните указания по защитному заземлению и занулению"
            }
            "Check the separate element list and its revision" => {
                "Проверьте отдельный перечень элементов и его редакцию"
            }
            "Use a larger sheet or a separate list to make room for the wiring drawing" => {
                "Увеличьте формат листа или подключите отдельный перечень элементов"
            }
            "See automation diagram" => {
                "Позиционные обозначения приборов см. на схеме автоматизации"
            }
            "See separate element list" => "Перечень элементов см. в отдельном документе",
            "Automation diagrams referenced by this sheet" => {
                "Ссылки на схемы автоматизации с позициями приборов"
            }
            "Confirm current revision" => "Подтвердить текущую редакцию",
            "Add FSA reference" => "Добавить ссылку на ФСА",
            "Wiring numbering note" => "Пояснение к нумерации проводок",
            "Protective earthing and neutral bonding" => "Защитное заземление и зануление",
            "On the drawing · from Form 7" => "На листе схемы · из формы 7",
            "Select the document again after replacing its attachment" => {
                "При замене файла выберите документ повторно"
            }
            "Edit these elements in the source wiring table" => {
                "Состав и количество элементов редактируются в исходной таблице проводок"
            }
            "Element name" => "Наименование",
            "Use a numeric protective core designation followed by N" => {
                "Укажите цифровое обозначение защитной жилы с буквой N"
            }
            "Specify the cable protective tube in the source table" => {
                "Укажите защитную трубу кабеля в исходной таблице"
            }
            "Provide a clear route for the protective connection" => {
                "Уточните трассу защитного соединения"
            }
            "Keep the protective connection inside the drawing area" => {
                "Разместите защитное соединение в пределах поля чертежа"
            }
            "Separate the protective connection from other drawing elements" => {
                "Устраните наложение защитного соединения на чертеже"
            }
            "Supply designation" => "Обозначение питания",
            "Supply pressure, MPa" => "Давление питания, МПа",
            "Length, mm" => "Длина, мм",
            "Side" => "Сторона",
            "Select a visible symbol for the auxiliary line" => {
                "Выберите обозначение, видимое на листе"
            }
            "Move the auxiliary line away from other drawing elements" => {
                "Устраните наложение вспомогательной линии на чертеже"
            }
            "Wireless line mark" => "Обозначение беспроводной линии",
            "Wave (variant a)" => "Волна (вариант а)",
            "Zigzag (variant b)" => "Зигзаг (вариант б)",
            "Pneumatic signal" => "Пневматический сигнал",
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
            "Coolant buffer" => "Буфер теплоносителя",
            "Coolant splitter" => "Разветвитель теплоносителя",
            "Coolant control valve" => "Регулирующий клапан теплоносителя",
            "Fully open resistance" => "Сопротивление при полном открытии",
            "Coolant mixer" => "Смеситель теплоносителя",
            "First branch flow (L/s)" => "Расход первой ветви (л/с)",
            "Second branch flow (L/s)" => "Расход второй ветви (л/с)",
            "Coolant composition" => "Состав теплоносителя",
            "Coolant concentration (% by mass)" => "Концентрация теплоносителя (% по массе)",
            "Coolant circuit" => "Контур теплоносителя",
            "Default coolant (30% propylene glycol by mass)" => {
                "Теплоноситель по умолчанию (30% пропиленгликоля по массе)"
            }
            "Propylene glycol" => "Пропиленгликоль",
            "Ethylene glycol" => "Этиленгликоль",
            "Sodium chloride brine" => "Раствор хлорида натрия",
            "Glycerol solution" => "Раствор глицерина",
            "Calcium chloride brine" => "Раствор хлорида кальция",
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
            "Conveyor guard tunnel" => "Защитный тоннель конвейера",
            "X spans the tunnel, Y is its outer height, Z follows the conveyor." => "X — наружная ширина, Y — высота, Z — длина вдоль конвейера.",
            "Staff detection only monitors the opening. It does not stop the robot." => "Завеса обнаруживает людей в проёме. Автоматической остановки робота нет.",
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
            "staff_present" => "Человек в проёме",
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
            "Robot motion blocked by guard" => "Движение робота заблокировано ограждением",
            "Layout conflicts" => "Компоновка",
            "Staff routes" => "Пути персонала",
            "Guard intersections" => "Пересечения ограждений",
            "Paths to service points" => "Пути к точкам обслуживания",
            "Paths to robot zones" => "Пути к зоне робота",
            "Conveyor tunnels" => "Тоннели конвейеров",
            "Curtains sensing staff" => "Завесы с персоналом в проёме",
            "Clear opening" => "Проём в свету",
            "No robot zones" => "Нет зон роботов",
            "Guard perimeter" => "Защитный контур",
            "Check guard placement" => "Проверить монтаж",
            "Robot zone exposed" => "Зона робота открыта",
            "No opening found" => "Зона отделена",
            "Amber: outside or staff · Red: exposed robot zone. Advisory only." => "Песочный — доступ извне или от персонала. Красный — открытая зона робота. Цвет пола не подтверждает безопасность.",
            "Advisory only. Not a safety assessment." => "Справочно. Не является оценкой безопасности.",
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
            "Product route" => "Маршрут изделия",
            "Customer orders" => "Заказы",
            "Plan optimization" => "Оптимизация плана",
            "DES calculation" => "Расчёт DES",
            "Testbed measurements" => "Замеры со стенда",
            "Overview" => "Обзор",
            "Equipment and stock" => "Оборудование и запасы",
            "Portfolio fulfilled" => "Выполнение портфеля заказов",
            "Planned good units" => "План годных",
            "Successful trials" => "Успешных испытаний",
            "Trials with controller errors" => "Испытаний с ошибками контроллера",
            "Mean portfolio output" => "Годные по портфелю, среднее",
            "Mean route output" => "Годные по техкарте, среднее",
            "Mean good units" => "Годные, среднее",
            "Good units · min–max" => "Годные, мин–макс",
            "Duration · P90" => "Длительность, P90",
            "Trial results" => "Результат испытания",
            "Unfinished batches" => "Незавершённые партии",
            "Both bars use the longest processing or blocking time as their scale." => {
                "Общая шкала до максимального времени обработки или блокировки."
            }
            "Equipment time" => "Время работы оборудования",
            "Processing, s" => "Обработка, с",
            "Blocked, s" => "Блокировка, с",
            "Material supplies" => "Поставки заготовок",
            "Time, s" => "Время, с",
            "Observations loaded" => "Наблюдения загружены",
            "No observations loaded" => "Наблюдения не загружены",
            "Enter a norm or use the testbed" => "Вручную или по замерам стенда",
            "Testbed transfers available" => "Есть замеры перемещений",
            "Feedback available" => "Получен ответ стенда",
            "Requires testbed feedback" => "Нужен ответ стенда",
            "Match each machine to a planned operation. Apply the mean or the measured distribution." => {
                "Сопоставьте станки с операциями в плане. Для каждой операции выберите среднее или распределение замеров."
            }
            "Measurement source" => "Источник замеров",
            "Set the time from readiness to acceptance for the selected transfer and product." => {
                "Задайте время от готовности до приёма для выбранной передачи и изделия."
            }
            "Select the response to a DES assignment and a replication. Recalculation creates a revised scenario and a comparison." => {
                "Выберите ответ стенда на задание DES и номер репликации. После пересчёта можно сохранить новый сценарий и сравнение с исходным."
            }
            "Select a feedback file or use the latest experiment." => {
                "Выберите файл ответа или используйте последний эксперимент."
            }
            "Open a .factory observation file or record operation durations on the testbed." => {
                "Откройте файл наблюдений .factory или запишите длительности операций на стенде."
            }
            "Machine and operation in the plan" => "Станок и операция в плане",
            "Skip machine" => "Не переносить",
            "Run setup" => "Параметры прогона",
            "Production plan" => "Производственный план",
            "Optimized settings" => "Параметры оптимизации",
            "DES run" => "Прогон",
            "First trial" => "Первое испытание",
            "Supplies and downtime" => "Поставки и простои",
            "Event journal" => "Журнал событий",
            "Previous page" => "Предыдущая страница",
            "Next page" => "Следующая страница",
            "Show on the technology system" => "Показать в технологической системе",
            "Transfer" => "Передача",
            "Source" => "Источник",
            "Planned maintenance, ms" => "Плановое ТО, мс",
            "Repair, ms" => "Ремонт, мс",
            "Mean" => "Среднее",
            "Save DES results…" => "Сохранить результаты DES…",
            "Save the passport, summary and event journal of the selected run" => {
                "Сохранить паспорт, сводку и журнал событий выбранного прогона"
            }
            "The model cannot be read. Use Validate to find the error." => {
                "Модель не читается. Нажмите «Проверить», чтобы найти ошибку."
            }
            "Queue a DES run with these settings. Two runs are calculated at a time." => {
                "Поставить прогон DES с этими параметрами в очередь. Одновременно выполняются два прогона."
            }
            "In this mode the duration limits how long lost output is replaced" => {
                "В этом режиме длительность ограничивает время восполнения потерь"
            }
            "Set up the run on the left and press Run DES. Results and the event journal appear here." => {
                "Задайте параметры слева и нажмите «Запустить DES». Здесь появятся результаты и журнал событий."
            }
            "The assignment is added to Latest files and can be replayed on the testbed" => {
                "Задание появится в файлах результата, его можно воспроизвести на стенде"
            }
            "Open testbed experiment" => "Открыть эксперимент на стенде",
            "Record operation durations or material transfers on the testbed" => {
                "Записать длительности операций или материальные передачи на стенде"
            }
            "Open observations…" => "Открыть наблюдения…",
            "Load saved testbed observations from a .factory file" => {
                "Загрузить сохранённые наблюдения стенда из файла .factory"
            }
            "Check whether a new order fits the accepted orders, shifts and maintenance plan" => {
                "Проверьте, укладывается ли новый заказ в принятые заказы, смены и график ТО"
            }
            "Find the reserve, batch size or schedule that meets the plan with the required probability" => {
                "Подберите резерв, размер партии или расписание, выполняющие план с заданной вероятностью"
            }
            "Node properties" => "Свойства узла",
            "Show the properties of the selected node or link" => {
                "Показать свойства выбранного узла или связи"
            }
            "Operation catalog with durations, scrap and assigned machines" => {
                "Каталог операций: длительности, брак и назначенные станки"
            }
            "Describe operations: input, result, duration and scrap" => {
                "Опишите операции: вход, результат, длительность и брак"
            }
            "Assign operations to testbed equipment and production cells" => {
                "Назначьте операции оборудованию стенда и производственным ячейкам"
            }
            "Draw sources, machines and consumers to plan equipment and routes" => {
                "Нарисуйте источники, станки и потребителей, чтобы планировать оборудование и техкарты"
            }
            "Build the product route step by step" => "Постройте маршрут изделия по шагам",
            "Project experiments" => "Эксперименты проекта",
            "Experiment name" => "Название эксперимента",
            "Save experiment to project" => "Сохранить эксперимент в проекте",
            "Export experiment…" => "Экспорт эксперимента…",
            "Repeat on the saved scene with the experiment commands" => {
                "Повторить на сохранённой сцене с командами эксперимента"
            }
            "Testbed data expected" => "Ожидались данные стенда",
            "Transfer durations to the plan" => "Перенести длительности в план",
            "Compare transfer norms" => "Сверить нормативы перемещений",
            "Record" => "Что записать",
            "The saved experiment scene is used" => "Используется сохранённая сцена эксперимента",
            "Without a file the latest assignment is used" => {
                "Без файла используется последнее задание"
            }
            "Seeds" => "Seed",
            "Run testbed experiment" => "Запустить эксперимент на стенде",
            "Replications calculated in parallel" => "Сколько репликаций считается параллельно",
            "set above" => "задаётся выше",
            "Norm" => "Норматив",
            "deviation" => "отклонение",
            "Split by stages" => "Разбивка по этапам",
            "Transfer norms" => "Нормативы перемещений",
            "A norm needs a transfer between route nodes." => {
                "Для норматива нужна передача между узлами маршрута."
            }
            "Transfer in the plan" => "Передача в плане",
            "Not set" => "Не задан",
            "Current norm from readiness to acceptance" => {
                "Действующий норматив от готовности до приёма"
            }
            "scene" => "сцена",
            "Transfer measured on the testbed" => "Замер передачи на стенде",
            "Select a result" => "Выберите результат",
            "Deviation from the norm" => "Отклонение от норматива",
            "Use the measured mean" => "Подставить измеренное среднее",
            "New norm" => "Новый норматив",
            "Accept transfer norm" => "Принять норматив перемещения",
            "Transfer norm saved" => "Норматив перемещения сохранён",
            "Feedback file" => "Файл обратной связи",
            "Accepted" => "Принято",
            "incomplete" => "незавершено",
            "diverted" => "перенаправлено",
            "Ready → accepted" => "Готовность → приём",
            "Waiting for release" => "Ожидание выдачи",
            "Movement" => "Движение",
            "No file selected" => "Файл не выбран",
            "Browse…" => "Обзор…",
            "Choose a file" => "Выбрать файл",
            "Clear" => "Очистить",
            "Save draft and continue…" => "Сохранить и продолжить…",
            "Open in planning" => "Открыть в планировании",
            "Review the recorded measurements and transfer them to the plan" => {
                "Просмотреть записанные замеры и перенести их в план"
            }
            "Choose what to record and press Run testbed experiment. To edit the scene, return to the Simulation tab." => {
                "Выберите, что записать, и нажмите «Запустить эксперимент на стенде». Для правки сцены вернитесь на вкладку «Симуляция»."
            }
            "Check a new order" => "Проверка добавления заказа",
            "Accepted orders" => "Действующие заказы",
            "No accepted orders yet." => "Пока нет принятых заказов.",
            "Select an output" => "Выберите выход",
            "pcs" => "шт.",
            "Due date" => "К сроку",
            "Decision time" => "Момент решения",
            "The moment in model time when the schedule may change" => {
                "Момент модельного времени, с которого может измениться расписание"
            }
            "Reliability" => "Надёжность",
            "Check and capacity settings" => "Параметры проверки и мощности",
            "Search variants" => "Вариантов поиска",
            "Look for extra output up to, pcs" => "Искать дополнительный выпуск до, шт.",
            "0 checks only the order" => "0 — проверить только заказ",
            "Cancel check" => "Отменить проверку",
            "Check cancelled" => "Проверка отменена",
            "Check the order" => "Проверить добавление заказа",
            "The conditions changed. Check the order again." => {
                "Условия изменились. Пересчитайте предложение."
            }
            "Goal" => "Цель",
            "Plan" => "План",
            "Search" => "Поиск",
            "Run an experiment on the testbed or open saved observations from the ribbon." => {
                "Запустите эксперимент на стенде или откройте сохранённые наблюдения на ленте."
            }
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
