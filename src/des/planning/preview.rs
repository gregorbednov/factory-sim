use super::*;

#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Deserialize, Default, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Request {
    pub law: Option<Law>,
    pub series: String,
    pub column: usize,
    pub groups: Option<usize>,
    pub factor: Option<u64>,
    pub delimiter: Option<char>,
    pub header: bool,
}
#[derive(Debug, Serialize)]
pub struct Preview {
    pub law: Law,
    pub mean: f64,
    pub sigma: f64,
    pub min: f64,
    pub max: f64,
    pub p50: f64,
    pub p90: f64,
    pub bars: Vec<u64>,
    pub n: u64,
    pub distinct: usize,
    pub recommended: usize,
    pub columns: usize,
    pub approximate: bool,
}
fn group(mut values: Vec<Point>, groups: usize) -> Vec<Point> {
    if groups == 0 || values.len() <= groups {
        return values;
    }
    let lo = values[0].value;
    let span = values.last().unwrap().value - lo;
    let mut bins = vec![
        Point {
            value: 0.,
            count: 0
        };
        groups
    ];
    for p in values.drain(..) {
        let j = (((p.value - lo) / span * groups as f64) as usize).min(groups - 1);
        let b = &mut bins[j];
        b.count += p.count;
        b.value += (p.value - b.value) * f64::from(p.count) / f64::from(b.count);
    }
    bins.retain(|b| b.count != 0);
    bins
}

fn series(f: Field, r: &Request) -> Result<(Law, usize, usize, usize)> {
    ensure!(r.series.len() <= 4_194_304, "Размер файла превышает 4 МБ");
    let factor = r.factor.unwrap_or(1);
    ensure!(
        factor > 0 && (factor == 1 || f.unit() == "мс"),
        "Проверьте единицы"
    );
    let mut rows = r
        .series
        .trim_start_matches('\u{feff}')
        .lines()
        .enumerate()
        .filter(|(_, s)| !s.trim().is_empty())
        .peekable();
    let first = rows.peek().context("Вставьте столбец измерений")?.1;
    let sep = r
        .delimiter
        .or_else(|| ['\t', ';'].into_iter().find(|c| first.contains(*c)));
    let columns = sep.map_or(1, |c| first.split(c).count());
    ensure!(r.column < columns, "В таблице столбцов: {columns}");
    if r.header {
        rows.next();
    }
    let mut values = vec![];
    let (lo, hi) = f.bounds();
    let mut real = false;
    for (i, line) in rows {
        ensure!(values.len() < 100_000, "Не более 100 000 строк");
        let cell = if let Some(c) = sep {
            ensure!(
                line.split(c).count() == columns,
                "Строка {} имеет другую ширину",
                i + 1
            );
            line.split(c).nth(r.column).unwrap()
        } else {
            line
        };
        let v = cell
            .trim()
            .trim_matches('"')
            .replace(',', ".")
            .parse::<f64>()
            .with_context(|| format!("Строка {} · требуется число", i + 1))?;
        real |= v.fract() != 0.;
        let x = v * factor as f64;
        ensure!(
            (lo..=hi).contains(&x),
            "Строка {} · допустимо {lo} … {hi} {}",
            i + 1,
            f.unit()
        );
        values.push(x);
    }
    ensure!(!values.is_empty(), "Нет данных после заголовка");
    values.sort_by(f64::total_cmp);
    let n = values.len();
    let mut points: Vec<Point> = vec![];
    for value in values {
        if let Some(p) = points.last_mut()
            && p.value == value
        {
            p.count += 1
        } else {
            points.push(Point { value, count: 1 });
        }
    }
    let distinct = points.len();
    let recommended = if real || distinct > 50 || columns > 1 {
        ((n as f64).sqrt().ceil() as usize).min(50).min(distinct)
    } else {
        0
    };
    let groups = r.groups.unwrap_or(recommended);
    ensure!(groups <= 100_000, "Слишком много групп");
    Ok((
        Law::Empirical {
            points: group(points, groups),
        },
        distinct,
        recommended,
        columns,
    ))
}

pub fn preview(f: Field, r: &Request) -> Result<Preview> {
    let (law, distinct, recommended, columns) = if let Some(law) = &r.law {
        ensure!(r.series.is_empty(), "Выберите закон или ряд данных");
        (law.clone(), 0, 0, 1)
    } else {
        series(f, r)?
    };
    law.check(f)?;
    let mut approximate = false;
    let mut data: Vec<(f64, u64)> = match &law {
        Law::Empirical { points } => points
            .iter()
            .map(|p| (f.quantize(p.value), u64::from(p.count)))
            .collect(),
        Law::Constant { value } => vec![(f.quantize(*value), 1)],
        _ => {
            approximate = true;
            let mut stream = Stream::new(&law, 0xc0ffee);
            (0..4096).map(|_| (stream.next(&law, f), 1)).collect()
        }
    };
    data.sort_by(|a, b| a.0.total_cmp(&b.0));
    let min = data[0].0;
    let max = data.last().unwrap().0;
    let mut bars = vec![0; if min == max { 1 } else { 32 }];
    let (mut n, mut mean, mut m2) = (0u64, 0., 0.);
    for &(x, count) in &data {
        n += count;
        let dx = x - mean;
        mean += dx * count as f64 / n as f64;
        m2 += count as f64 * dx * (x - mean);
        let i = if max == min {
            0
        } else {
            (((x - min) / (max - min) * 32.) as usize).min(31)
        };
        bars[i] += count;
    }
    let percentile = |p| {
        let mut total = 0;
        for &(v, c) in &data {
            total += c;
            if total * 100 >= p * n {
                return v;
            }
        }
        max
    };
    Ok(Preview {
        law,
        mean,
        sigma: (m2 / n as f64).max(0.).sqrt(),
        min,
        max,
        p50: percentile(50u64),
        p90: percentile(90u64),
        bars,
        n,
        distinct,
        recommended,
        columns,
        approximate,
    })
}
