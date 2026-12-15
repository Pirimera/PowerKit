# AlwaysTop

[Kullanıcı kılavuzu](README.md) · [English](../always-top.md)

AlwaysTop bir pencereyi diğerlerinin üstünde tutar. Böylece başka bir
uygulamada çalışırken bir video, bir not ya da bir terminal görünür kalır.
Aynı anda istediğiniz kadar pencere sabitlenebilir.

## Sabitleme ve bırakma

| Nereden | Nasıl |
| --- | --- |
| Klavye | Pencereye tıklayın, ardından Win+Ctrl+T tuşlarına basın. Aynı kısayol sabitlemeyi kaldırır |
| Tepsi menüsü | **Pencereyi üstte tut**, son kullandığınız uygun pencereyi sabitler veya bırakır. Onay işareti bu pencerenin sabit olduğunu gösterir |
| Always Top sayfası | **Sabitle veya bırak** aynı işi yapar |

Varsayılan olarak sabitlenen pencerenin çevresinde renkli bir kenarlık görünür. Always Top
sayfası ve tepsi menüsü, tek pencere sabitse başlığını, birden fazla pencere
sabitse sayısını gösterir. Sabit bir pencereyi kapattığınızda sayfa ve
tepsi simgesinin araç ipucu otomatik olarak güncellenir.

İkinci bir pencereyi sabitlediğinizde ilki sabit kalır. **Ana Sayfa**
üzerinden AlwaysTop'u kapattığınızda veya PowerKit'ten çıktığınızda tüm
sabitlemeler kalkar.

## Sabitlenmiş pencereler

**Always Top** sayfasını açın veya tepsideki AlwaysTop alt menüsünden
**Sabitlenmiş pencereler** seçeneğini seçin. Her satırda pencerenin başlığını,
varsa uygulama simgesini ve pencerenin opaklığını görebilirsiniz.

- **Göster** pencereyi öne getirir. Pencere simge durumundaysa geri yükler.
- Satırdaki **−** ve **+** düğmeleri yalnızca o pencerenin opaklığını değiştirir.
  Yüzde yerine çizgi görünüyorsa PowerKit opaklığı okuyamıyordur.
  Bu durumda iki düğme de devre dışıdır.
- **Bırak** seçtiğiniz pencerenin sabitlemesini kaldırır. Sayfadaki veya
  tepsideki **Tümünü bırak** komutu pencereleri kapatmadan tüm sabitlemeleri kaldırır.

Dar pencerelerde düğmelerin adını görmek için fareyi simgenin üzerine getirin.

## Pencere opaklığını ayarlama

Sabit bir pencereye tıklayın. Win+Ctrl+- opaklığı azaltır, Win+Ctrl++
artırır. Opaklık %20 ile %100 arasında 10 puanlık adımlarla değişir.
Tepsideki opaklık komutları yalnızca **Pencereyi üstte tut** işaretliyken
etkindir. Sabitlenmemiş bir pencereye geçtiğinizde diğer pencerelerin
opaklığı değişmez.

Sabitlemeyi kaldırdığınızda pencere önceki opaklığına döner. Windows
opaklığı veya pencerenin önceki üstte kalma ayarını hemen geri yükleyemezse
pencereyi ve PowerKit'i açık bırakın. PowerKit arka planda yeniden dener.

## Ayarlar

| Ayar | Ne yapar |
| --- | --- |
| Etkinleştirme kısayolu | Öndeki pencereyi sabitler ya da bırakır. Varsayılan Win+Ctrl+T |
| Opaklığı artır, Opaklığı azalt | Varsayılanlar Win+Ctrl++ ve Win+Ctrl+- |
| Kenarlığı göster | Varsayılan olarak açık. Kapatırsanız tüm kenarlıklar gizlenir. Pencereler sabit kalır ve diğer kenarlık ayarlarınız korunur |
| Yuvarlatılmış köşeler | Varsayılan olarak açık. Her pencere için Windows'un köşe ayarını izler. Düz köşeli kenarlık için kapatın |
| Sistem vurgu rengini kullan | Kenarlık Windows vurgu rengini alır. Bir **Kenarlık rengi** seçmek için kapatın |
| Kenarlık opaklığı | %10 ile %100 arası. Varsayılan %100 |
| Kenarlık kalınlığı | %100 ekran ölçeğinde 1 ile 32 piksel arası. Varsayılan 4 |
| Ses çal | Bir pencere sabitlendiğinde ya da bırakıldığında ve opaklığı değiştiğinde bir Windows sesi çalar |

## Bilmekte fayda var

- Varsayılan kısayol kullanımdaysa PowerKit aynı tuşu Win+Alt ile dener.
  Etkin bir araca atadığınız kısayol önceliklidir. Always Top sayfasında
  etkin kısayolu veya çakışma uyarısını görebilirsiniz.
- PowerKit kısayolları ve kenarlık ayarlarını kaydeder. Sabitlemeler ve
  pencere opaklığı yeni oturuma taşınmaz.
- PowerKit bir pencerenin başlangıçtaki opaklık ayarlarını okuyamazsa
  sizi uyarır ve ayarları değiştirmez.
- PowerKit'in kendi pencereleri ve görev çubuğu sabitlenemez.
- Yönetici olarak çalışan bir uygulamanın penceresi sabitlenemez.
- Pencere simge durumuna küçültüldüğünde kenarlık gizlenir.

Bu değişiklikte liste, gerçek uygulamalar arasında geçiş, tepsi komutları,
kısayol çakışmaları, opaklığın geri yüklenmesi ve farklı ekranlarda
kenarlığın görünümü elle doğrulanmadı.
