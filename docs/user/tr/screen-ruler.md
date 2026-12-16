# ScreenRuler

[Kullanıcı kılavuzu](README.md) · [English](../screen-ruler.md)

ScreenRuler, çizdiğiniz dikdörtgenin boyutlarını veya ekranda algıladığı
iki kenar arasındaki uzaklığı ölçer.

## Ölçme

Win+Ctrl+Shift+M tuşlarına basın, tepsi menüsünde **ScreenRuler** öğesini
ya da Screen Ruler sayfasında **Ölçümü başlat** düğmesini seçin. Araç
çubuğu ilk açılışta ana ekranın üstünde görünür. Ölçüm aracını çubuktan
seçin veya kısayolunu kullanın.

| Araç | Kısayol | Ne ölçer |
| --- | --- | --- |
| Sınırlar | Ctrl+1 | Sürüklediğiniz dikdörtgeni |
| Aralık | Ctrl+2 | İşaretçinin çevresindeki en yakın kenarlara uzaklığı, iki yönde |
| Yatay aralık | Ctrl+3 | Aynısını, yalnızca sola ve sağa |
| Dikey aralık | Ctrl+4 | Aynısını, yalnızca yukarı ve aşağı |

- **Sınırlar** aracında fare düğmesini bıraktığınızda dikdörtgenin
  boyutları panoya kopyalanır. Hemen yeni bir dikdörtgen çizebilirsiniz.
- **Aralık araçlarında** Shift tuşuna basmadan tıkladığınızda ölçüm
  panoya kopyalanır ve araç çubuğu kapanır.
- Ölçümü ekranda tutmak için fare düğmesini bırakırken **Shift** tuşunu
  basılı tutun. Sonraki kopyalara ekranda tuttuğunuz ölçümler de ayrı
  satırlarda eklenir.
- Etkin aracı yeniden seçtiğinizde işaretler temizlenir ve araç çubuğu
  açıkken masaüstünü kullanabilirsiniz. Araç değiştirmek de işaretleri siler.
- Bitirmek için **Esc** tuşuna basın. Sınırlar aracında Esc, ekranda
  tuttuğunuz ve o anda fareyle çizdiğiniz dikdörtgenlerin boyutlarını da kopyalar.
  Kapat düğmesi kopyalama yapmadan ölçümü sonlandırır.
- Yuvarlak köşeli araç çubuğunu taşımak için noktalı tutamaçta farenin
  birincil düğmesini basılı tutup sürükleyin. Sürüklerken tutamacın ipucu
  gizlenir. Düğmeyi bıraktığınızda çubuk durur. Tutamaca tek tıklamak
  çubuğu taşımaz. Çubuk, PowerKit kapanana kadar aynı yerde açılır.
- Başka bir uygulamaya geçtiğinizde sürmekte olan çizim iptal edilir.
  Windows oturumunu kilitlediğinizde, oturum bağlantısını kestiğinizde
  veya bilgisayarı uykuya aldığınızda ScreenRuler kapanır.

## Klavyeyle ölçme

Bir araç seçip işaretçiyi ölçmek istediğiniz alana getirin. **Yön tuşları**
işaretçiyi her adımda bir ekran pikseli taşır. **Ctrl** tuşunu basılı
tutarsanız her adımda on piksel ilerlersiniz.

- **Sınırlar** aracında ilk köşede **Enter** tuşuna basın. Karşı köşeye
  ilerleyip ölçümü kopyalamak için yeniden **Enter** tuşuna basın.
  **Esc** klavyeyle başladığınız dikdörtgeni iptal eder. Oturumu bitirmek
  için tekrar **Esc** tuşuna basın.
- **Aralık araçlarında** **Enter** ölçümü kopyalar ve aracı kapatır.
- Ölçümü ekranda tutmak için **Shift+Enter** ile tamamlayın.
- Araç çubuğu ve liste düğmeleri arasında **Tab** veya **Shift+Tab** ile
  gezinin. Seçili düğmeyi **Boşluk** ile çalıştırın. Yön tuşlarıyla ölçüme
  dönebilirsiniz.

## Ölçümleri gözden geçirme

**Ölçümler** listesini açıp kapatmak için araç çubuğuna sağ tıklayın veya
**Ctrl+L** tuşlarına basın. Altta yeterli yer yoksa liste çubuğun üstünde
açılır. Farklı araçlarla aldığınız
ölçümler alınma sırasına göre listelenir. Araç seçili olmasa bile bir satırın
üzerine gelerek ekrandaki yerini görebilirsiniz. Satırdaki düğmelerle sonucu
kopyalayabilir veya kaldırabilirsiniz. Ekranda tuttuğunuz bir ölçümü
kaldırdığınızda işareti de silinir. **Tümünü kopyala** her ölçümü ayrı bir
satıra yazar. **Tümünü temizle** bütün sonuçları ve işaretleri kaldırır.

Araç değiştirdiğinizde işaretler silinir, liste korunur. ScreenRuler'ı
kapattığınızda veya ekran düzeni değiştiğinde liste temizlenir. Ölçümler
diske kaydedilmez. Birden çok aralık ölçümünü aynı oturumda incelemek için
ölçümleri Shift ile tamamlayın.

## Kenar algılamayı ayarlama

Aralık araçları, komşu satır veya sütunlarda aynı renk geçişini arayarak
silik panel kenarlarını ve ince ayırıcıları algılar. Bu küçük farkları
yok saymak için toleransı 30’un üzerine çıkarabilirsiniz. Pikselleri aynı
renkte olan iki alanı ayrı ölçebilmek için aralarında görünür bir sınır gerekir.

Fare tekerleğini çevirdiğinizde tolerans her çentikte 15 birim artar
veya azalır. Hassas tekerleklerde küçük hareketler bir çentiğe ulaşana
kadar birikir. Çizgiler renk geçişinde erken duruyorsa toleransı artırın.
Silik bir kenarı aşıyorsa azaltın. Bu ayar, araç çubuğunu kapatana veya
**Piksel toleransı** değerini değiştirene kadar geçerlidir. Araç çubuğunda
0 ile 255 arasındaki değer kısa süre görünür. Kayıtlı değere dönmek için
**Ctrl+0** tuşlarına basın.

## Ayarlar

| Ayar | Ne yapar |
| --- | --- |
| Ölçüm kısayolu | Varsayılan Win+Ctrl+Shift+M |
| Varsayılan kip | Araç çubuğu açıldığında seçili olan araç. Varsayılan Yok |
| Ölçerken ekranı sürekli yakala | Varsayılan olarak aracı seçtiğiniz anda alınan ekran görüntüsü üzerinde ölçüm yaparsınız. Bu ayarı açarsanız Sınırlar ile canlı görüntü üzerinde çizim yapabilirsiniz. Aralık araçları da işaretçinin bulunduğu ekrandaki değişiklikleri izler |
| Renk kanalı başına kenar algılama | Varsayılan olarak tolerans kırmızı, yeşil ve mavi kanallarındaki farkların toplamına uygulanır. Bu ayarı açarsanız her kanala ayrı ayrı uygulanır |
| Piksel toleransı | İki pikselin kenar sayılması için ne kadar farklı olması gerektiği. Varsayılan 30 |
| Birim | Piksel değerinin yanında inç, santimetre, milimetre ya da DIP gösterir. Varsayılan yalnızca piksel |
| Çapraz çizgilere ayak çiz | Ölçüm çizgilerinin uçlarına küçük işaretler çizer. Varsayılan olarak açıktır |
| Çizgi stili | Varsayılan **Sabit renk** seçtiğiniz rengi kullanır. **Otomatik kontrast** arka plana göre çizginin her noktasında siyah veya beyazı seçer. **Dış çizgili** seçtiğiniz renge zıt bir kenarlık ekler |
| Çizgi rengi | Varsayılan `#FF4500`. Otomatik kontrast seçildiğinde gizlenir |
| Ölçüm kopyalandığında bildirim göster | Başarılı kopyalamadan sonra araç kapansa bile sonucu kısa süre gösterir. Varsayılan olarak açıktır |

## Pano ve birimler

ScreenRuler ek birim seçtiğinizde piksel değerini de gösterir. Panoya
yalnızca seçili birimdeki ölçüm kopyalanır. Piksel seçiliyse `px` eki
yazılmaz. Her ölçümde DIP için ilgili ekranın ölçeği, fiziksel birimler
içinse ekranın bildirilen boyutu kullanılır. Windows ekran boyutunu
bildirmezse inç, santimetre ve milimetre değerleri inç başına 96 piksel
varsayılarak hesaplanır ve yaklaşık sonuç verir.

Pano meşgul kalırsa aynı ölçümü kopyalamak için **Yeniden Dene**,
ölçmeye devam etmek için **İptal** seçeneğini kullanın.

Otomatik testlerde yapay veriler ve bağımsız PowerKit pencereleri kullanılır.
Fiziksel fareyle sürükleme ve ekranlar arası taşıma elle denenmedi.
