# Doğruluk raporu, 1 Ocak 2027

Aday sürümün motor kaynaklarının SHA-256 özeti `9fc48726588027fa1afa34d1d0ad1dba6a1554c09cd265d80717d08a45b2db34`.
"Önce" sütunu, çalışmaya başlamadan saklanan kaynaklardan derlenen sürümdür. İki sürüm de aynı makinede (Apple M1 Max, 10 çekirdek),
aynı fotoğraflarla ve aynı ölçüm programıyla ölçüldü.

## Sonuç

1. **Sessiz hatalar azaldı.** Sessiz hata, yanlış değerin `ok` durumuyla dönmesidir.
   - Etiketli fotoğraflarda sessiz soru hatası 2'den 0'a indi.
   - Çizilmiş 336 zor fotoğrafta 189'dan 1'e, ağır katlanmış 80 fotoğrafta 733'ten 0'a indi.
   - Sessiz rakam hatası bu iki çizilmiş kümede 18'den 0'a indi.
2. **Tam doğru okunan form sayısı artmadı.** Her kümede doğru soru ve tam form sayısı öncekiyle aynı. Etiketli fotoğraflardaki kazanç,
   hatayı düzeltmek değil, yakalayıp incelemeye göndermektir.
3. **İnceleme yükü arttı.** Etiketli fotoğraflarda 6.084 alandan 6.559 alana (%8), çizilmiş zor fotoğraflarda 7.379'dan 11.245'e (%52) çıktı.
4. **Hedeflere ulaşılmadı.** Ayrıntı aşağıda.

Yeni, bağımsız ve insan tarafından doğrulanmış bir test kümesi yoktur. Bu rapordaki hiçbir sayı, hiç görülmemiş gerçek fotoğraflardaki başarıyı kanıtlamaz.

## Hedefler

| Hedef | Durum |
|---|---|
| Gözlenen sessiz hata 0 | **Ulaşılmadı.** Etiketli sorularda 0. Bir sınav numarası etiketiyle çelişiyor: fotoğraftaki işaret net, etiketi insan doğrulamadı. Çizilmiş fotoğraflarda 1 soru kaldı |
| Soruların en az %99,99'u doğru | **Ulaşılmadı.** Normal %99,961 (38.585/38.600), zor %99,769 (41.025/41.120), gerçek %99,804 (17.837/17.872) |
| Normal formların en az %99'u tam doğru | **Ulaşılmadı.** 262/276 (%94,9) |
| Zor formların en az %95'i tam doğru | **Ulaşılmadı.** 240/295 (%81,4); gerçek fotoğraflar 89/112 (%79,5) |
| Uzun vadede %99,9 tam form | **Ulaşılmadı.** Ölçmek için de binlerce bağımsız form gerekir |

Yüzdeler bütün kümelerin toplamıdır; geliştirmede kullanılan kümeler de içindedir.

## Etiketli fotoğraflar, önce ve sonra

Ok işareti değişen değeri gösterir; tek değer varsa değişmemiştir. Reddedilen geçerli formlar paydada kalır. `development`, `development101`,
`phone18` ve `crumpled` geliştirme verisidir. `validation` ve `validation101` yalnız gerileme denetimidir. `final` ve `final101` daha önce defalarca görülmüştür;
aday sabitlendikten sonra bir kez çalıştırıldı ve sonuçlarına göre hiçbir şey değiştirilmedi.

| Küme | Baskı | Zorluk | Fotoğraf / form | Doğru soru | Cevapları tam | Kimlik dahil tam | Tam ve incelemesiz | Sessiz soru / kimlik | İncelemedeki alan |
|---|---|---|---|---|---|---|---|---|---|
| development | V2 | zor | 38 / 22 | 5.316/5.320 (%99,925) | 34 | 34 | 0 | 0 / 0 | 486 → **504** |
| development | V2 | normal | 12 / 12 | 1.680/1.680 (%100,000) | 12 | 12 | 9 | 0 / 0 | 5 |
| development | V1 | gerçek | 46 / 46 | 7.318/7.336 (%99,755) | 36 | 36 | 1 | 0 / 0 | 393 → **419** |
| development101 | V2 | zor | 80 / 40 | 11.188/11.200 (%99,893) | 69 | 69 | 0 | 0 / 0 | 941 → **996** |
| development101 | V2 | normal | 120 / 60 | 16.795/16.800 (%99,970) | 115 | 115 | 13 | 0 / 0 | 534 → **543** |
| phone18 | V2 | zor | 12 / 3 | 1.519/1.560 (%97,372) | 2 | 0 | 0 | 2 → **0** / 0 | 244 → **284** |
| phone18 | V2 | normal | 6 / 5 | 799/800 (%99,875) | 5 | 5 | 1 | 0 / 0 | 27 → **31** |
| crumpled | V2 | zor | 3 / 1 | 357/360 (%99,167) | 1 | 1 | 0 | 0 / 0 | 27 → **44** |
| validation | V2 | zor | 20 / 12 | 2.798/2.800 (%99,929) | 18 | 18 | 0 | 0 / 0 | 231 → **246** |
| validation | V2 | normal | 4 / 4 | 560/560 (%100,000) | 4 | 4 | 2 | 0 / 0 | 10 |
| validation | V1 | gerçek | 23 / 23 | 3.658/3.667 (%99,755) | 18 | 16 | 1 | 0 / 1 | 436 → **470** |
| validation101 | V2 | zor | 40 / 20 | 5.581/5.600 (%99,661) | 29 | 29 | 0 | 0 / 0 | 512 → **539** |
| validation101 | V2 | normal | 60 / 30 | 8.398/8.400 (%99,976) | 58 | 58 | 10 | 0 / 0 | 254 → **258** |
| final | V2 | zor | 62 / 36 | 8.675/8.680 (%99,942) | 57 | 57 | 0 | 0 / 0 | 764 → **810** |
| final | V2 | normal | 14 / 14 | 1.960/1.960 (%100,000) | 14 | 14 | 11 | 0 / 0 | 5 |
| final | V1 | gerçek | 43 / 43 | 6.861/6.869 (%99,884) | 37 | 37 | 0 | 0 / 0 | 475 → **624** |
| final101 | V2 | zor | 40 / 20 | 5.591/5.600 (%99,839) | 32 | 32 | 0 | 0 / 0 | 460 → **484** |
| final101 | V2 | normal | 60 / 30 | 8.393/8.400 (%99,917) | 54 | 54 | 8 | 0 / 0 | 280 → **287** |

| Küme | Baskı | Zorluk | Boş hatası | Çoklu işaret hatası | Bildirilen kimlik hatası | Ret | Yanlış kabul | Etiketi bilinmeyen: soru, işaretli, kesin | p50 / p95 sn |
|---|---|---|---|---|---|---|---|---|---|
| development | V2 | zor | 2/2.403 | 1/42 | 0 | 0 | 0/0 | 760, 0, 0 | 0,30 / 0,38 → 0,40 / 0,52 |
| development | V2 | normal | 0/699 | 0/1 | 0 | 0 | 0/0 | 240, 0, 0 | 0,28 / 1,06 → 0,41 / 1,30 |
| development | V1 | gerçek | 12/4.691 | 0/1 | 0 | 0 | 0/4 | 24, 17, 2 | 0,54 / 4,31 → 0,74 / 5,81 |
| development101 | V2 | zor | 9/4.312 | 0/44 | 0 | 0 | 0/0 | 1600, 0, 0 | 0,29 / 0,39 → 0,34 / 0,49 |
| development101 | V2 | normal | 5/6.904 | 0/14 | 0 | 0 | 0/0 | 2400, 0, 0 | 0,28 / 0,36 → 0,34 / 0,43 |
| phone18 | V2 | zor | 0/328 | 9/21 | 17 | 0 | 0/0 | 360, 0, 0 | 1,82 / 11,29 → 1,89 / 11,13 |
| phone18 | V2 | normal | 0/154 | 0/3 | 0 | 0 | 0/0 | 160, 0, 0 | 0,60 / 2,02 → 0,70 / 2,11 |
| crumpled | V2 | zor | 0/0 | 0/0 | 1 | 0 | 0/0 | 120, 3, 0 | 1,23 / 1,31 → 1,29 / 1,37 |
| validation | V2 | zor | 0/1.268 | 0/24 | 0 | 0 | 0/0 | 400, 0, 0 | 0,31 / 0,36 → 0,36 / 0,42 |
| validation | V2 | normal | 0/148 | 0/0 | 0 | 0 | 0/0 | 80, 0, 0 | 0,30 / 0,35 → 0,35 / 0,40 |
| validation | V1 | gerçek | 5/2.384 | 0/0 | 2 | 0 | 0/4 | 13, 7, 1 | 0,59 / 27,60 → 0,70 / 9,67 |
| validation101 | V2 | zor | 16/2.408 | 2/26 | 0 | 0 | 0/0 | 800, 0, 0 | 0,28 / 0,53 → 0,35 / 0,53 |
| validation101 | V2 | normal | 2/4.050 | 0/14 | 0 | 0 | 0/0 | 1200, 0, 0 | 0,29 / 0,36 → 0,35 / 0,45 |
| final | V2 | zor | 3/3.629 | 2/67 | 0 | 0 | 0/0 | 1240, 0, 0 | 0,29 / 0,45 → 0,33 / 0,47 |
| final | V2 | normal | 0/942 | 0/2 | 0 | 0 | 0/0 | 280, 0, 0 | 0,28 / 0,42 → 0,32 / 0,45 |
| final | V1 | gerçek | 3/4.693 | 0/1 | 0 | 0 | 0/9 | 11, 8, 2 → **11, 8, 1** | 0,64 / 12,98 → 0,72 / 11,38 |
| final101 | V2 | zor | 5/2.492 | 0/14 | 0 | 0 | 0/0 | 800, 0, 0 | 0,29 / 0,42 → 0,33 / 0,48 |
| final101 | V2 | normal | 7/3.456 | 0/6 | 0 | 0 | 0/0 | 1200, 0, 0 | 0,27 / 0,37 → 0,33 / 0,40 |
{('zor', 'old', 'questions'): 41120, ('zor', 'new', 'questions'): 41120, ('zor', 'old', 'questions_correct'): 41025, ('zor', 'new', 'questions_correct'): 41025, ('zor', 'old', 'sheets'): 295, ('zor', 'new', 'sheets'): 295, ('zor', 'old', 'sheets_exact'): 240, ('zor', 'new', 'sheets_exact'): 240, ('zor', 'old', 'sheets_unattended'): 0, ('zor', 'new', 'sheets_unattended'): 0, ('zor', 'old', 'silent_errors'): 2, ('zor', 'new', 'silent_errors'): 0, ('zor', 'old', 'identity_silent'): 0, ('zor', 'new', 'identity_silent'): 0, ('zor', 'old', 'in_review'): 3665, ('zor', 'new', 'in_review'): 3907, ('normal', 'old', 'questions'): 38600, ('normal', 'new', 'questions'): 38600, ('normal', 'old', 'questions_correct'): 38585, ('normal', 'new', 'questions_correct'): 38585, ('normal', 'old', 'sheets'): 276, ('normal', 'new', 'sheets'): 276, ('normal', 'old', 'sheets_exact'): 262, ('normal', 'new', 'sheets_exact'): 262, ('normal', 'old', 'sheets_unattended'): 54, ('normal', 'new', 'sheets_unattended'): 54, ('normal', 'old', 'silent_errors'): 0, ('normal', 'new', 'silent_errors'): 0, ('normal', 'old', 'identity_silent'): 0, ('normal', 'new', 'identity_silent'): 0, ('normal', 'old', 'in_review'): 1115, ('normal', 'new', 'in_review'): 1139, ('gerçek', 'old', 'questions'): 17872, ('gerçek', 'new', 'questions'): 17872, ('gerçek', 'old', 'questions_correct'): 17837, ('gerçek', 'new', 'questions_correct'): 17837, ('gerçek', 'old', 'sheets'): 112, ('gerçek', 'new', 'sheets'): 112, ('gerçek', 'old', 'sheets_exact'): 89, ('gerçek', 'new', 'sheets_exact'): 89, ('gerçek', 'old', 'sheets_unattended'): 2, ('gerçek', 'new', 'sheets_unattended'): 2, ('gerçek', 'old', 'silent_errors'): 0, ('gerçek', 'new', 'silent_errors'): 0, ('gerçek', 'old', 'identity_silent'): 1, ('gerçek', 'new', 'identity_silent'): 1, ('gerçek', 'old', 'in_review'): 1304, ('gerçek', 'new', 'in_review'): 1513}

- "Kimlik dahil tam", kimlik etiketi olan formlarda kimliği de sayar. Gerçek fotoğrafların çoğunda kimlik etiketi yoktur.
- "Yanlış kabul", form olmayan etiketli fotoğraflardan form sanılanlardır. Gerçek kümelerde böyle 17 fotoğraf var, hepsi reddedildi.
- Etiketi bilinmeyen sorular doğruluk oranına katılmaz. 120 soruluk formlarda q61–80 ve q141–160 etiketsizdir.
- Süreler aynı anda on fotoğraf okunurken ölçüldü. Tek yükteki süreler aşağıdadır.

### Bağımsız alt küme

Bazı formların fotoğrafları birden çok kümede bulunur. `phone18` ve `crumpled` içindeki bütün formlar başka kümelerde de vardır; ikisi de bağımsız kanıt sayılmaz.

| Küme | Bağımsız form | Fotoğraf | Doğru soru | Tam form | Sessiz |
|---|---|---|---|---|---|
| development | 78 | 96 | 14.314/14.336 | 82 | 0 |
| development101 | 97 | 194 | 27.104/27.120 | 179 | 0 |
| validation | 39 | 47 | 7.016/7.027 | 38 | 0 soru, 1 kimlik |
| validation101 | 47 | 94 | 13.099/13.120 | 81 | 0 |
| final | 93 | 119 | 17.496/17.509 | 108 | 0 |
| final101 | 48 | 96 | 13.506/13.520 | 84 | 0 |

`final` içindeki 93 bağımsız formda sessiz soru hatası görülmedi. Bundan en fazla şu çıkar: %95 güvenle, benzer formların en çok %3,2'sinde
sessiz soru hatası vardır. Küme daha önce görüldüğü için gerçek belirsizlik daha büyüktür.

### Alt kümelerdeki gerilemeler

- Hiçbir kümede doğru soru, tam form veya incelemesiz form sayısı azalmadı.
- İnceleme en çok `final` gerçek fotoğraflarında arttı: 475'ten 624'e. Artışın 145'i dört fotoğraftan geliyor.
- Düz fotoğraflarda okuma süresi yaklaşık altıda bir uzadı.

## Çizilmiş zor fotoğraflar

Boş V1 ve V2 formlarına işaretler çizildi, sonra 14 zor çekim koşulu hesaplandı. Doğru cevaplar çizimden bilinir. Tohumlar (201, 202, 203) yenidir ve ayarlama sırasında
kullanılmadı. Çizim gerçek fotoğrafın yerini tutmaz; yalnız iki sürümü karşılaştırır.

| Ölçüm | Baskı | Fotoğraf | Doğru soru | Sessiz soru | Sessiz rakam | Tam form | İncelemedeki alan |
|---|---|---|---|---|---|---|---|
| 14 koşul | V1 | 168 | 26.341 → **26.331** / 26.880 | 161 → **0** | 0 | 114 | 3.614 → **5.186** |
| 14 koşul | V2 | 168 | 26.513 → **26.514** / 26.880 | 28 → **1** | 3 → **0** | 118 | 3.765 → **6.059** |
| Yalnız katlanma | V1 | 40 | 5.119 → **5.372** / 6.400 | 673 → **0** | 15 → **0** | 14 | 1.454 → **3.018** |
| Yalnız katlanma | V2 | 40 | 6.130 / 6.400 | 60 → **0** | 0 | 21 | 1.520 → **2.525** |

- **Düzelen hata:** yalnız yatay katlanmış V1 formlarında. İki ölçümün toplamında 513 yanlış soru düzeldi.
- **Geri çekilen doğru cevap:** aynı formlarda önceden doğru olan 270 soru artık değersiz, `ambiguous` dönüyor. Net kazanç 243 sorudur.
- **Yakalanan hata:** geri kalan bütün kazanç, sessiz hatanın incelemeye gitmesidir.
- **Form olmayan resimler:** çizgili kâğıt, tablo, takvim ve benzeri 72 resimden önce 2'si form sanılıyordu, şimdi hiçbiri.
- **En büyük bedel hareket bulanıklığında:** 12 V2 fotoğrafında inceleme 221'den 1.174 alana çıktı; oysa 1.920 sorunun hepsi doğru okunmuştu. Bulanık basılı soru numaraları ayırt
  edilemediği için sütunun yerinde olduğu kanıtlanamıyor. Bu, aday sabitlendikten sonra görüldü ve final sonuçlarını geçersiz kılmamak için değiştirilmedi.

## Etiketsiz gerçek fotoğraflar

`optik-forms/` içinden daha önce bakılmamış 196 fotoğraf iki sürümle okundu. Etiket olmadığı için buradan doğruluk oranı çıkmaz.

- Kesin okunan hiçbir değer başka bir kesin değere dönüşmedi.
- 429 alan aynı değerle `ok` yerine incelemeye gitti; inceleme 2.185'ten 2.614 alana çıktı.
- Önceki sürümün tek bir kesin alan bulamadığı bir fotoğraf artık reddediliyor.

## Bulunan hatalar

| Önem | Kök neden | Düzeltme | Regresyon testi | Ölçülen etki |
|---|---|---|---|---|
| Kritik | Yatay kat basılı bir satırı yutunca sonraki cevaplar komşu sorulara kayıyor, çemberler yine kusursuz oturuyordu | [`numbers.rs`](../crates/engine/src/numbers.rs) ve [`grid.rs`](../crates/engine/src/grid.rs): soru numaralarının resimleri on satır arayla karşılaştırılır. Satır atlaması iki kanıtla görülürse şeritler taşınır, blok her durumda incelemeye gider | `a_fold_that_hides_a_row_never_shifts_the_answers` | Yalnız yatay kat: sessiz soru 637 → 0, doğru soru net +243 |
| Kritik | Dikey kat bir şık sütununu yutunca cevaplar yandaki şıkka kayıyordu | `grid.rs`, [`read.rs`](../crates/engine/src/read.rs): çember basılı olmayan yerler ve numara yerine harf gören bloklar incelemeye gider | `a_fold_that_hides_a_column_never_shifts_the_answers` | Yalnız dikey kat: sessiz soru 96 → 0, rakam 15 → 0 |
| Kritik | İlk düzeltme, taşıdığı satırları fazla geniş bir aralıkta kesin sayıyordu (bağımsız denetim buldu) | `grid.rs`: her blok kendi kanıtını ister, taşınan blok kuşkulu kalır | Aynı testte 0,764 / 28 durumu | Denetçinin örneğinde 9 sessiz hata → 0 |
| Yüksek | Koyu işaretin yanındaki soluk iz veya kırışık gölgesindeki işaret fark edilmiyordu | `read.rs`, `is_hinted`: kuşkulu soru `low_confidence` olur, koyu cevap korunur | `a_faint_mark_that_dims_its_letter_is_reported` | `phone18`: sessiz 2 → 0. Düzeltme değil, bildirim |
| Yüksek | Değeri boş metin olan bir şık işaretlenince birleşik numara bir hane eksik, ama kullanılabilir dönüyordu | [`results.rs`](../crates/api/src/results.rs): böyle hane eksik sayılır, numara `usable: false` olur | `odd_templates_do_not_pass_for_good_numbers` | Ölçülen kümelerde örneği yok |
| Orta | Form olmayan tablo ve çizgili kâğıt boş form sanılıyordu | [`lib.rs`](../crates/engine/src/lib.rs), `says_nothing` | `other_pictures_are_refused` | Yanlış kabul 2/72 → 0/72 |
| Orta | Formu bulunamayan resimler çok uzun deneniyordu | `grid.rs`, `is_restless` | Süre ölçümü | Tek yükte en yavaş resim 100 → 24 sn |

V2 baskı dosyasının konumları şablonla 0,17 mm içinde uyuşuyor. Baskı geometrisi hata kaynağı değil.

### Denemeler

Kazanç göstermeyen denemeler varsayılan akışa alınmadı; hepsi [EXPERIMENTS.md](EXPERIMENTS.md) içinde yazılı. Son turda sözleşme testi bir yanlış alarm yakaladı: çok sayıda A işaretli temiz bir örnekte
80 kesin cevap incelemeye gidiyordu. Ölçüt düzeltildi; 1.276 etiketli blokta artık hiç alarm vermiyor.

### Bağımsız denetim

Çalışmaya katılmayan bir ajan (`gpt-6.3-astra`, düşünme düzeyi yüksek) 12 bulgu bildirdi. Kritik ikisi yeniden üretilip düzeltildi, dokuzu daha düzeltildi. Tek şıklı özel şablonlarla ilgili bulgu eskiden beri vardır ve yalnız
belgelendi. Yanlış alarm düzeltmesi denetimden sonra yapıldı; onu testler ve bu rapordaki ölçümler sınadı, ikinci bir denetçi değil.

## Hız

Aynı anda tek fotoğraf, saniye:

| Fotoğraflar | Sayı | p50 | p95 | En yavaş |
|---|---|---|---|---|
| validation, V1 telefon | 23 | 0,42 → 0,47 | 3,22 → 3,22 | 6,50 → 6,60 |
| validation, V2 çizim | 24 | 0,23 → 0,27 | 0,28 → 0,32 | 0,30 → 0,33 |
| phone18, V2 telefon | 18 | 1,29 → 1,36 | 10,97 → 11,03 | 10,97 → 11,03 |
| validation, form değil | 4 | 14,88 → 6,38 | – | 100,46 → 23,70 |

## Servis

Ölçümler aday sürümün çalışan HTTP servisinde yapıldı.

- 17 istemci denetiminin 17'si geçti; Docker kabında da 17'si geçti.
- `validation` kümesinin 51 fotoğrafı doğrudan ve HTTP üzerinden aynı değer ve durumları verdi.
- 2 işçi ve 2 saniye sınırla iki yavaş resim 2,00 saniyede 504 aldı. İşçiler okumayı bitirene kadar sonraki iyi fotoğraf 3,4 saniye bekledi.
- Kuyruk doluyken `/api/ready` 503, yeni istek `Retry-After: 2` ile 503 döndü. Yük bitince servis düzeldi.

Eski istemciler değişiklik yapmadan çalışır. Yanıta yeni eklenenler: `retake`, `metadata.template`, birleşik numaralarda `digits` ve `usable`. Resimler yalnız istenirse döner.

### Örnekler

Örnekler kısaltıldı; `…` çıkarılan yeri gösterir. Numaralar uydurmadır.

**Başarılı.** Numara yalnız `usable` doğruysa eşleştirmede kullanılmalıdır.

```bash
curl -F image=@fixtures/images/v2_photo.jpg localhost:8080/api/omr/process
```

```json
{"status": "success", "file_name": "v2_photo.jpg",
 "response": {"KurumNo": "000454", "ExamNo": "0011", "PhoneNumber": "5001234567", "q1": "A", "…": "…"},
 "review": {"needs_review": false, "reasons": [], "threshold": 0.25, "confidence": null,
  "fields": {"ExamNo": {"value": "0011", "status": "ok", "digits": ["0", "0", "1", "1"], "usable": true,
                        "confidence": 0.532, "flag": "ok", "flags": []}, "…": "…"}},
 "review_queue": [], "retake": {"recommended": false, "reasons": []},
 "metadata": {"template": "tyt_v2", "…": "…"}}
```

**Elle inceleme.** Kırışık bir çizim; iki işaretli hane ve kuşkulu sorular var.

```json
{"status": "success",
 "response": {"PhoneNumber": "50150748959", "q1": "D", "…": "…"},
 "review": {"needs_review": true, "reasons": ["low_confidence", "multi_marked"],
  "fields": {"PhoneNumber": {"value": "50150748959", "status": "multi_marked", "usable": false,
                             "digits": ["5", "0", "1", "5", "0", "7", "4", "89", "5", "9"], "…": "…"},
             "q1": {"value": "D", "status": "low_confidence", "confidence": 0.25, "…": "…"}}},
 "review_queue": ["kurum2", "kurum4", "kurum5", "q1", "…"],
 "retake": {"recommended": true, "reasons": ["many_uncertain"]}}
```

**Yeniden çekim.** HTTP durumu 200'dür; `status` alanına bakın.

```json
{"status": "error", "error_code": "marker_not_found", "message": "Sheet not found in image",
 "review": {"needs_review": true, "reasons": ["processing_error", "marker_not_found"], "fields": {}, "…": "…"},
 "retake": {"recommended": true, "reasons": ["marker_not_found"]}}
```

**Kısmen başarısız toplu istek.** `POST /api/omr/batch`, iki resim.

```json
{"status": "success", "total": 2, "successful": 1, "failed": 1, "review_count": 1,
 "review_queue": [{"file_name": "stress_lined_0.png", "reasons": ["processing_error", "marker_not_found"]}],
 "results": [{"file_name": "v2_photo.jpg", "status": "success", "…": "…"},
             {"file_name": "stress_lined_0.png", "status": "error", "error_code": "marker_not_found", "…": "…"}]}
```

Bozuk bir resim dosyası ise bütün isteği 400 `invalid_image` ile geri çevirir; bu davranış eskisiyle aynıdır.

## Üçüncü baskı (V3), deneysel

V3, V2'ye altı kenar işareti ekler. Çizilmiş fotoğraflarda (tohum 204, baskı başına 84) yatay katta yanlış soru V2'de 25, V3'te 3 oldu. Dikey katta ve diğer koşullarda kazanç yok; toplam tam form V2'de 61, V3'te 60.
Gerçek baskı ve telefon fotoğrafıyla sınanmadığı için API onu kullanmaz. V1 ve V2 desteği değişmedi.

## Kabul denetimleri

Hepsi aday sürümün kaynaklarıyla çalıştı ve geçti:

```bash
cargo fmt --all -- --check
cargo check --workspace --all-targets --all-features --locked
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --all-features --locked        # süre için parçalara bölünüp paralel çalıştırıldı
cargo bench --workspace --locked --no-run             # yalnız derleme, hız ölçümü değildir
cargo run --release --locked -p omr-eval -- samples   # 33 açık örnekte 1.864/1.864 alan
docker build --tag omr-api:dogruluk .                 # ve CI'daki tekli, toplu ve sağlık adımları (arm64)
```

Ölçümü yinelemek için:

```bash
cargo run --release --locked -p omr-eval -- accuracy validation --out outputs/validation.json
cargo run --release --locked -p omr-eval -- stress --count 6 --seed 201 --out outputs/stress.json
cargo run --release --locked -p omr-eval -- stress --count 20 --seed 203 --only fold --out outputs/fold.json
```

Ham sonuçlar yerelde `outputs/v2026-12-31/final/` altındadır ve Git'e girmez. Eski sürüm `baseline/`, aday sürüm `candidate/` klasöründedir.

## Kalan riskler

- **Yutulan işaret:** katın içinde kalan işaret görünmez; soru kesin boş dönebilir. Ayarlamada kullanılan bir tohumda (731) 22 V2 formunda 3 böyle soru vardı.
- **Tek tek haneler:** çizilmiş bir dikey katta kurum numarasının iki hanesi yanlışken `ok` kaldı. Numaranın bütünü `usable: false` ve incelemedeydi. Haneleri tek başına kullanmayın.
- **Gerçek fotoğraf etiketleri:** hiçbiri insan tarafından doğrulanmadı. Kalan 35 gerçek soru hatası çoğunlukla tek başına soluk leke, soluk ikinci işaret ve bulanıklıktır.
- **V1 numaraları:** kurum ve sınav numarası tek satırdır; rakam sırası ve tekrarı işaretlenemez. Çok haneli numara için V2 gerekir.
- **Zaman aşımı:** 504 alan okuma arka planda sürer ve işçiyi meşgul eder.
- **`confidence` olasılık değildir**, yalnız sıralama puanıdır.

## Gereken yeni örnekler

1. Hiç görülmemiş en az 300 bağımsız gerçek form, yarısı V2; iki kişi birbirinden habersiz etiketlemeli. Hiç sessiz hata çıkmazsa üst sınır %1 olur.
2. Aynı formların düz, elde tutulan, katlanmış, kırışık, gölgeli ve hareketli telefon çekimleri.
3. Silinmiş ve çok soluk işaretli formlar; doğru cevabı dolduran kişi yazmalı.
4. Gerçek kâğıda basılmış V3, aynı koşullarda V2 ile yan yana.
5. Form olmayan kâğıtların fotoğrafları.
