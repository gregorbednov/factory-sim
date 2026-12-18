# Расчётный модуль DWSIM для Factory Sim

Обычная установка Factory Sim работает без DWSIM и .NET. Существующие проекты без выбранного решателя сохраняют встроенную модель. Установка модуля, переменная окружения и открытие файла не меняют выбор решателя. Для проекта с моделью `dwsim`, `mixed` или явно заданным составом теплоносителя нужен модуль. Если он недоступен, запуск остановится с диагностикой. Выбор в документе сохранится.

## Установка для испытаний

Архивы предназначены для внутренней проверки. Публичное распространение пока не согласовано. Используйте доверенный источник и сравните SHA-256 архива с контрольной суммой сборщика. Запуск модуля даёт процессу права пользователя. Требуются `dotnet` в PATH и Microsoft.NETCore.App 10 или совместимая более новая версия той же архитектуры, что и модуль. Для Linux также нужны Fontconfig и libstdc++. На NixOS обеспечьте доступ к библиотекам через окружение запуска.

Выбирайте архитектуру процесса .NET. Для Windows ARM64 с .NET x64 под эмуляцией используйте вариант x64.

Закройте Studio. Распакуйте каталог `dwsim` целиком в соответствующий каталог `modules`. Сохраните прежний каталог отдельно. Не объединяйте разные версии.

| Платформа | Архив | Каталог modules |
|---|---|---|
| Windows x64 | `factory-sim-dwsim-win-x64.zip` | `%LOCALAPPDATA%\factory-sim\modules` |
| Windows ARM64, дополнительная сборка модуля | `factory-sim-dwsim-win-arm64.zip` | `%LOCALAPPDATA%\factory-sim\modules` |
| macOS Intel | `factory-sim-dwsim-osx-x64.zip` | `~/Library/Application Support/factory-sim/modules` |
| macOS Apple Silicon | `factory-sim-dwsim-osx-arm64.zip` | `~/Library/Application Support/factory-sim/modules` |
| Linux x86-64 | `factory-sim-dwsim-linux-x64.zip` | `${XDG_DATA_HOME:-$HOME/.local/share}/factory-sim/modules` |
| Linux ARM64 | `factory-sim-dwsim-linux-arm64.zip` | `${XDG_DATA_HOME:-$HOME/.local/share}/factory-sim/modules` |

Файл `DWSIM.WaterTankReference.dll` должен находиться в `modules/dwsim`. В старых версиях Studio укажите DLL вручную. Для удаления переместите каталог модуля за пределы `modules`. На macOS не отключайте проверку подписи системы. Неподписанные архивы требуют проверки на целевом компьютере.

В Studio откройте ленту симуляции и нажмите **Включить DWSIM** или **Выбрать модуль DWSIM…** для ручного указания DLL. Сохраните проект, если хотите закрепить выбор. Путь к DLL остаётся на компьютере. В браузере внешний процесс недоступен.

## Выбор модели и запуск

```sh
factory-sim run examples/heated-tank.factory --ticks 120
factory-sim run examples/heated-tank.factory --dwsim --ticks 120
factory-sim migrate-water examples/heated-tank.factory --output tank-dwsim.factory
factory-sim run tank-dwsim.factory --ticks 120
factory-sim run tank-dwsim.factory --factory-water --ticks 120
```

Первые две команды сравнивают решатели без изменения файла. `migrate-water` создаёт отдельный документ и не перезаписывает существующий файл. Для MCP откройте сохранённый проект командой `factory-sim mcp tank-dwsim.factory`. Команда `run --factory-water` доступна только для совместимых схем. Для неподдерживаемого контура явный запрос DWSIM завершается ошибкой. В смешанных проектах выбор делается для каждого связного контура целиком.

Параметры `run --dwsim-worker /путь/DWSIM.WaterTankReference.dll` и `run --dwsim-step-ms 250` также включают расчёт DWSIM на один запуск. Шаг по умолчанию равен 500 мс. Приоритет поиска у явно выбранной DLL, затем у `FACTORY_SIM_DWSIM_WORKER`, DLL рядом с приложением и пользовательской установки. Ошибочный явный путь блокирует запуск. Каталог открытого проекта не входит в автоматический поиск.

## Сборка и проверка

Сборщик использует собственный CoolProp для шести целей. Ревизии, SHA-256 исходников, компилятора и готовых файлов зафиксированы в `packaging/dwsim/coolprop.json`. Импортированные библиотеки DWSIM в профиль не попадают.

На Linux x86-64 с .NET SDK для net10.0, Python 3.12+, Git, Bash и tar выполните из корня Factory Sim. Первый шаг загружает в кэш только недостающие входные файлы и компилирует все варианты. Второй использует проверенные результаты.

```sh
export COOLPROP_CACHE="$PWD/target/coolprop-inputs"
export COOLPROP_BUILDS="$PWD/target/coolprop-native"
bash packaging/dwsim/build-coolprop.sh --download "$COOLPROP_CACHE" "$COOLPROP_BUILDS" \
    linux-x64 linux-arm64 win-x64 win-arm64 osx-x64 osx-arm64
DWSIM_DOWNLOAD=1 packaging/dwsim/build-targets.sh ../dwsim11 target/dwsim-candidates
python3 packaging/dwsim/dependency-kit.py target/dwsim-candidates "$COOLPROP_CACHE" --download
```

Сборка v2 компилирует Math.NET Numerics из проверенного архива исходников. Переменная `DWSIM_DOWNLOAD=1` разрешает загрузить его при первом запуске. Для отдельного кэша укажите `DWSIM_SOURCE_CACHE`, по умолчанию используется `COOLPROP_CACHE`. В поставку входят только две готовые библиотеки NuGet, Newtonsoft.Json и управляемая часть SkiaSharp. Для сборки из основного архива исходники Math.NET уже включены.

Модуль работает с водой, пропиленгликолем, этиленгликолем, глицерином, хлоридом натрия и хлоридом кальция в пределах рецептур Factory Sim. Общие базы веществ, импорт произвольных схем DWSIM, Python, отчёты, графики и нативная отрисовка Skia исключены из профиля.

Если кэш уже заполнен, достаточно задать `COOLPROP_CACHE` и запустить `build-targets.sh` без переменной `COOLPROP_BUILDS`. Тогда компиляция CoolProp выполняется автоматически, без сетевых запросов к поставщикам исходников. Для NuGet необходим собственный кэш или сеть. Для повторной сборки выберите новый каталог результата.

Для частичной сборки укажите нужные идентификаторы после выходного каталога. Исходный коммит должен быть доступен в локальном репозитории DWSIM. Сборщик извлекает его по `packaging/dwsim/REVISION` и формирует отдельные архивы. Профиль `factory-headless-v2` собирает только проекты, необходимые процессу расчёта. В нём отключены внешние компоненты CAPE-OPEN, автоматическая раскладка схем, редакторы Avalonia, таблицы Excel, реактор Reaktoro и вариант RK45 из Oslo. Для Factory Sim зарегистрированы Steam Tables (IAPWS-IF97) и CoolProp (Incompressible Mixtures). Этот профиль предназначен только для протокола Factory Sim. Для пересмотра закреплённой версии необходимо проверить преобразования в `worker_profile.py` и повторить сравнение результатов. Старый комплект пусконаладки с Nautilus проверяется отдельно.

На целевой ОС из корня Factory Sim запустите проверку с подходящим исполняемым файлом и архивом. Пример для Windows

```powershell
python packaging/dwsim/check-target.py target/release/factory-sim.exe factory-sim-dwsim-win-x64.zip
```

Проверка сверяет состав и контрольные суммы файлов, архитектуру нативных библиотек, работу без модуля, обнаружение в каталоге пользователя, водяной и гликолевый контуры. Для решения о распространении проверьте `components.json`, тексты в `licenses` и соответствующие исходники. Рядом с ZIP создаётся `factory-sim-dwsim-source.tar.gz` с фактическими исходниками расчётного процесса до компиляции и инструкцией `FACTORY-SIM.txt`. Для сборки из этого архива нужны .NET SDK и пакеты NuGet. Внешние DLL из каталога `lib` исходного репозитория не требуются. Исходный код сторонних пакетов проверяется отдельно.

[Область применимости физических моделей](dwsim-tank-reference.md) · [Стенд с ПЛК](dwsim-commissioning-stand.md) · [План замены DWSIM](roadmap.md)
