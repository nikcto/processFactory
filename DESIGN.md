---
name: "Фабрика процессов"
description: "Конструктор производства для схемы потока и расчёта смены"
colors:
  action: "#2457d3"
  action-hover: "#1947b7"
  bg-selected: "#ebf1ff"
  bg-app: "#f7f9fc"
  bg-surface: "#ffffff"
  bg-hover: "#eff3f8"
  text-primary: "#162537"
  text-secondary: "#546377"
  border-subtle: "#dce2eb"
  border-control: "#c8d1de"
  diagram-grid: "#ccd6e4"
  diagram-stock-fill: "#ffe4a8"
  status-success: "#1f6846"
  status-success-bg: "#f0f6f2"
  status-warning: "#7d460c"
  status-warning-bg: "#faf5ec"
  status-danger: "#9e2f33"
  status-danger-bg: "#fbf1f1"
  status-provisional: "#52477d"
  status-provisional-bg: "#f4f3f8"
  status-sync: "#1d5f66"
  status-sync-bg: "#f1f6f7"
typography:
  auth-brand:
    fontFamily: "-apple-system,BlinkMacSystemFont,\"Segoe UI\",Arial,sans-serif"
    fontSize: "2.0625rem"
    fontWeight: 700
    lineHeight: 1.14
    letterSpacing: "-1px"
  projects-title:
    fontFamily: "-apple-system,BlinkMacSystemFont,\"Segoe UI\",Arial,sans-serif"
    fontSize: "1.75rem"
    fontWeight: 700
    lineHeight: 1.214286
    letterSpacing: "-.65px"
  auth-heading:
    fontFamily: "-apple-system,BlinkMacSystemFont,\"Segoe UI\",Arial,sans-serif"
    fontSize: "1.5625rem"
    fontWeight: 700
    lineHeight: 1.3
    letterSpacing: "-.45px"
  workspace:
    fontFamily: "-apple-system,BlinkMacSystemFont,\"Segoe UI\",Arial,sans-serif"
    fontSize: "1.25rem"
    fontWeight: 600
    lineHeight: 1.3
  section:
    fontFamily: "-apple-system,BlinkMacSystemFont,\"Segoe UI\",Arial,sans-serif"
    fontSize: "1rem"
    fontWeight: 600
    lineHeight: 1.375
  panel:
    fontFamily: "-apple-system,BlinkMacSystemFont,\"Segoe UI\",Arial,sans-serif"
    fontSize: ".875rem"
    fontWeight: 600
    lineHeight: 1.428571
  body:
    fontFamily: "-apple-system,BlinkMacSystemFont,\"Segoe UI\",Arial,sans-serif"
    fontSize: ".875rem"
    fontWeight: 400
    lineHeight: 1.428571
  help:
    fontFamily: "-apple-system,BlinkMacSystemFont,\"Segoe UI\",Arial,sans-serif"
    fontSize: ".75rem"
    fontWeight: 400
    lineHeight: 1.5
rounded:
  object: "6px"
  node: "7px"
  control: "8px"
  registry: "12px"
  dialog: "14px"
  auth: "16px"
spacing:
  space-1: "4px"
  space-2: "8px"
  space-3: "12px"
  space-4: "16px"
  space-5: "20px"
  space-6: "24px"
  space-8: "32px"
  space-10: "40px"
  space-12: "48px"
components:
  button-primary:
    backgroundColor: "{colors.action}"
    textColor: "{colors.bg-surface}"
    rounded: "{rounded.control}"
    padding: "6px 12px"
    typography: "{typography.body}"
  button-primary-hover:
    backgroundColor: "{colors.action-hover}"
    textColor: "{colors.bg-surface}"
    rounded: "{rounded.control}"
    padding: "6px 12px"
    typography: "{typography.body}"
  button-secondary:
    backgroundColor: "{colors.bg-surface}"
    textColor: "{colors.text-primary}"
    rounded: "{rounded.control}"
    padding: "6px 12px"
    typography: "{typography.body}"
  button-danger:
    backgroundColor: "{colors.bg-surface}"
    textColor: "{colors.status-danger}"
    rounded: "{rounded.control}"
    padding: "6px 12px"
    typography: "{typography.body}"
  button-text:
    textColor: "{colors.action}"
    rounded: "{rounded.control}"
    padding: "6px 12px"
    typography: "{typography.body}"
  button-disabled:
    backgroundColor: "{colors.bg-app}"
    textColor: "{colors.text-secondary}"
    rounded: "{rounded.control}"
    padding: "6px 12px"
    typography: "{typography.body}"
  input:
    backgroundColor: "{colors.bg-surface}"
    textColor: "{colors.text-primary}"
    rounded: "{rounded.control}"
    padding: "7px 10px"
    typography: "{typography.body}"
  tab-selected:
    textColor: "{colors.action}"
    padding: "10px 14px"
    typography: "{typography.panel}"
  status-warning:
    backgroundColor: "{colors.status-warning-bg}"
    textColor: "{colors.status-warning}"
    rounded: "{rounded.control}"
    padding: "4px 8px"
    typography: "{typography.help}"
  auth-form:
    backgroundColor: "{colors.bg-surface}"
    textColor: "{colors.text-primary}"
    rounded: "{rounded.auth}"
    padding: "10px 36px 29px"
  node-selected:
    backgroundColor: "{colors.bg-selected}"
    textColor: "{colors.text-primary}"
    rounded: "{rounded.node}"
  dialog:
    backgroundColor: "{colors.bg-surface}"
    textColor: "{colors.text-primary}"
    rounded: "{rounded.dialog}"
    padding: "0px"
    typography: "{typography.body}"
---
# Design System: Фабрика процессов

## Overview

**Creative North Star: "Рабочий лист фабрики"**

На светлом поле видны белые рабочие области. Синий знак фабрики помогает узнать приложение на входе, в списке проектов и в редакторе. Тонкие линии отделяют команды от данных. Внутри схемы те же линии показывают направление потока.

Пользователь сверяет длительность операции на схеме, в свойствах и в таблице. Во всех трёх местах название читается первым, единицы стоят рядом с числом, а табличные цифры сохраняют ширину разрядов.

**Key Characteristics:**

- Подчёркивание показывает текущий лист, заливка и контур выделяют объект.
- На схеме цвет верхней черты повторяет образец из каталога.
- Сводка подписывает источник чисел и различает ноль и отсутствие данных.

## Colors

Синий связывает команды и выбор. Нейтральные оттенки удерживают границы строк и панелей на втором плане.

### Primary

- **Активный синий** (#2457d3) обозначает основную кнопку, текущую вкладку, фокус и контур выбора. При наведении на основную кнопку он темнеет (#1947b7).
- **Выделение** (#ebf1ff) заполняет выбранный узел и активный инструмент.

### Neutral

- **Фон приложения** (#f7f9fc) окружает белые поверхности (#ffffff). Этот же фон задан в манифесте и на холсте редактора. Точки холста (#ccd6e4) задают шаг сетки.
- **Основной текст** (#162537) используется для названий и чисел, **вторичный** (#546377) для пояснений, единиц и подписей.
- **Разделитель** (#dce2eb) отделяет строки и панели. У стандартных полей более заметный контур (#c8d1de), у полей входа и поиска проектов он темнее (#aebaca). При наведении обычная кнопка получает фон #eff3f8.

### Состояния и типы объектов

Зелёный (#1f6846) означает готовность, янтарный (#7d460c) предупреждает об ожидании записи, красный (#9e2f33) сопровождает ошибку или удаление. Для предварительных данных предусмотрен фиолетовый (#52477d), для синхронизации бирюзовый (#1d5f66). У каждого состояния есть светлый фон с суффиксом `-bg`.

На схеме верхняя черта обозначает тип объекта. У склада она зелёная, у выпуска красная, у сборки и ОТК бирюзовая. Красная черта на выходе потока сама по себе не означает ошибку. Стикер отличается жёлтой заливкой (#ffe4a8).

## Typography

Системный гротеск задан переменной `--font-ui`. Цифры в таблицах и строке сохранения используют `tabular-nums lining-nums`. Размеры ниже приведены для корневого кегля 16px.

- Название приложения на входе (33px, 700) соседствует со знаком высотой 56px. Заголовок формы меньше (25px, 700).
- В проектах заголовок страницы (28px, 700) крупнее заголовка метрик (20px, 600). Разделы используют 16px, в метриках 18px.
- Рабочий текст и заголовок панели занимают одну строку высотой 20px при кегле 14px. Заголовок плотнее (600). Подсказки и состояние записи набраны 12px с интерлиньяжем 18px.
- В исходном масштабе SVG название операции занимает 13px, детали 12px. Масштабирование меняет их вместе со схемой.

## Layout

Шкала отступов кратна 4px. В группе действий между кнопками 8px, между парными полями 12px, между полями формы 16px. На входе отдельный ритм с зазором 17px между полями и 7px от подписи до ввода.

- Форма входа занимает до 500px по центру. До 33rem поля страницы уменьшаются до 12px с каждой стороны, знак до 44px. До 19rem вкладки идут в один столбец.
- Реестр проектов занимает до 1160px. До 48rem поиск и сортировка идут друг под другом, данные строки получают подписи, справа остаётся 44px под меню.
- От 1100px редактор отводит 64px инструментам, 224px открытому каталогу и 304px свойствам. Схема занимает остаток и расширяется при закрытии панелей. Шаг точек при масштабе 100% составляет 20px.
- До 1099px команды сворачиваются в меню, боковые панели открываются поверх схемы. До 760px инструменты переходят под холст и очереди. Управление масштабом находится под SVG.
- В метриках числовые таблицы прокручиваются внутри своей области. До 767px подробности БКИЗП раскрываются в потоке страницы.

## Elevation & Depth

Постоянные панели разделены линиями в 1px. У меню, диалога и временных панелей общая тень (0 8px 28px rgb(23 43 64 / 18%)). Под диалогом фон затемняется основным цветом текста с долей 36%. У формы входа мягкая двойная тень (0 10px 36px #192b460c, 0 1px 3px #192b4606).

## Shapes

У образца каталога радиус 6px, у узла схемы 7 единиц SVG, у полей и кнопок 8px. Реестр и блок возврата к проекту используют 12px, диалог 14px, форма входа 16px. Вкладки имеют прямой нижний край.

## Components

- **Кнопки.** Обычная кнопка белая с рамкой, основная синяя с белым текстом, удаление выделено красным текстом и контуром. Текстовые команды обходятся без видимой рамки. Базовый минимум высоты 36px, в проектах 40px, на входе 48px. Сенсорная цель для обычных кнопок 44px. Недоступные команды получают серый текст и светлый фон.
- **Ввод.** Подпись стоит над полем. Клавиатурный фокус обозначен синей обводкой 2px с отступом 2px. У полей входа своя синяя граница и светлый ореол 3px. Ошибку поясняет текст рядом с полем.
- **Навигация.** У активной вкладки входа, листа или метрик синяя линия снизу. Ряд листов прокручивается горизонтально. При наведении на название проекта появляется подчёркивание.
- **Схема.** У выбранного узла светло-синяя заливка и синий контур толщиной 2,5 единицы SVG. Для фокуса предусмотрена дополнительная обводка с отступом 4px. Выбранная связь становится толще, её подпись получает начертание 600.
- **Метрики.** Значение и единица читаются вместе. Ячейки сводки разделены общей сеткой. Поворот указателя у БКИЗП обозначает раскрытие. При запросе уменьшенного движения CSS отключает переходы и анимации.
- **Диалог.** Обычная ширина 496px, расширенная 744px. До 599px внутренний отступ уменьшается с 24px до 16px. При высоте до 380px диалог прокручивается целиком.

## Do's and Don'ts

### Do:

- **Do** сохранять под активной вкладкой линию 2px и выделять подпись начертанием 600.
- **Do** подписывать состояние сохранения и источник чисел словами.
- **Do** оставлять таблице собственную прокрутку, а схеме доступные кнопки масштаба.

### Don't:

- **Don't** закрывать крайние узлы плавающей панелью масштаба.
- **Don't** подменять пропуск нулём или называть прогноз фактом.
- **Don't** разносить строки реестра по отдельным карточкам с тенями.
