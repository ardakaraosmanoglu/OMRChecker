use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use omr_engine::imaging::{decode, encode_png};
use omr_engine::{Engine, Photo, Template};

const PHOTO: &[u8] = include_bytes!("../../../fixtures/images/v2_photo.jpg");

fn bench(c: &mut Criterion) {
    let template = |text| Template::from_json(&serde_json::from_str(text).unwrap()).unwrap();
    let v1 = template(include_str!("../../../templates/tyt_v1.json"));
    let v2 = template(include_str!("../../../templates/tyt_v2.json"));
    let marker = include_bytes!("../../../templates/omr_marker.jpg");
    let marker = decode(marker, &Default::default()).unwrap().0;
    let photo = Photo::decode(PHOTO, 50_000_000).unwrap();
    let sheet = Engine::default().read(&photo, &v2, None).unwrap();

    c.bench_function("decode a photo", |b| {
        b.iter(|| Photo::decode(black_box(PHOTO), 50_000_000).unwrap())
    });
    c.bench_function("read a known sheet", |b| {
        b.iter(|| {
            Engine::default()
                .read(black_box(&photo), &v2, None)
                .unwrap()
        })
    });
    c.bench_function("read one of two sheets", |b| {
        b.iter(|| {
            Engine::default()
                .read_any(black_box(&photo), &[&v1, &v2], Some(&marker))
                .unwrap()
        })
    });
    c.bench_function("annotated page as PNG", |b| {
        b.iter(|| encode_png(&sheet.annotated(black_box(&photo))))
    });
}

criterion_group! {
    name = benches;
    config = Criterion::default().sample_size(20);
    targets = bench
}
criterion_main!(benches);
