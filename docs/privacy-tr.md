# PowerKit gizlilik bildirimi

[English](../PRIVACY.md) · Son güncelleme 17 Aralık 2026

PowerKit, Piri Medya’nın Windows masaüstü uygulamasıdır. PowerKit hesabı açmadan
kullanabilirsiniz. Uygulama dosyaları, ekran piksellerini ve giriş olaylarını
bilgisayarınızda işler. Bu verileri analiz veya reklam amacıyla Piri Medya’ya
göndermez. Bazı araçlar arka plandaki güncelleme denetimleri sırasında da
çevrimiçi hizmetlere bağlanır.

## Araçların eriştiği bilgiler

- **Always On** bilgisayarınızı uyanık tutmak için güç ve oturum durumunu izler.
  Oturumu bir uygulamaya bağlarsanız seçtiğiniz işlemin çalışıp çalışmadığını
  denetler ve adını gösterir. **Always Top** pencereleri sabitleyip
  yönetebilmeniz için pencereleri tanır, başlıklarını ve simgelerini okur.
  PowerKit yeniden başladığında etkin oturumları veya sabitlenmiş pencereleri
  geri yüklemez.
- **Screen Ruler** ölçüm sırasında ekran piksellerini bellekte işler.
  Ekranınızda görünen hassas bilgiler de bu görüntüye girebilir. PowerKit ekran
  görüntülerini veya ölçümleri diske kaydetmez. Sonuçlar Windows panosuna
  kopyalanabilir. Panoda Windows’un geçmiş ve eşitleme ayarları geçerlidir.
- **Media Renamer** eklediğiniz dosya ve klasörleri, aynı ada sahip ilişkili
  dosyalarla birlikte okur. Ad önerileri için dosya yollarını, tarihleri ve
  kamera bilgilerini kullanır. Ayrıntılar ekranında, varsa fotoğrafta kayıtlı
  GPS koordinatları gibi ek bilgiler de görünebilir. Araç onayınızla dosya
  adlarını değiştirir. Medyanızı internete yüklemez ve dosya içeriğini
  değiştirmez. Paylaşılan veya eşitlenen bir klasör seçerseniz dosya hizmetiniz
  ad değişikliklerini diğer cihazlara aktarabilir.
- **Power Mouse** başlangıçta kapalıdır. Açtığınızda atamalarınızı uygulamak
  için fare hareketlerini, düğme ve ilgili klavye olaylarını, bağlı cihaz
  bilgilerini işler. Desteklenen farelerden model, bağlantı, donanım kimliği,
  ayar ve pil bilgilerini okuyabilir. Metin eylemleri, kaydettiğiniz metni etkin
  uygulamaya yazar. PowerKit ayrıca tanımladığınız veya kaydettiğiniz
  kısayolları işler.
- **Power Store** yüklü yazılımların adlarını, kimliklerini, kaynaklarını,
  sürümlerini ve varsa kurulum tarihleriyle yollarını okur. Bu bilgilerle
  yazılımları listeler, güncellemeleri denetler ve istediğiniz işlemleri
  yürütür. Dışa aktarılan paket listeleri kurulum seçeneklerini içerebilir.
  Paylaşmadan önce bu listeleri gözden geçirin.

## Çevrimiçi bağlantılar

**Paket aramaları ve güncellemeler.** Power Store başlangıçta açıktır.
Varsayılan ayarlarla PowerKit çalışmaya başladıktan bir dakika sonra, ardından
altı saatte bir güncellemeleri denetler. Power Store’u açmak veya listeyi
yenilemek de yeni bir denetim başlatabilir. Etkin paket yöneticileri,
yapılandırılmış kaynaklarına paket kimliklerini, sürümleri ve arama metnini
gönderebilir. pnpm veya Bun içeren aramalarda sorgu herkese açık npm kayıt
hizmetine gönderilir. Yüklü yazılımlar listesinde filtreleme bilgisayarınızda
yapılır. Power Store güncellemeleri otomatik olarak kurmaz.

Paket veya paket yöneticisi kurulumu sırasında Microsoft Store’a, WinGet’e,
GitHub’a, paket depolarına ve yazılım yayıncılarına bağlantı kurulabilir.
Seçtiğiniz araçlar ve yükleyiciler kendi ayarlarını, hesaplarını ve günlüklerini
kullanabilir. Bu hizmetlerin kendi gizlilik uygulamaları geçerlidir. PowerKit’in
kendi güncellemelerini Microsoft Store yönetir.

**Görseller.** Power Store, UniGetUI’nin herkese açık simge dizinini GitHub’dan
indirip paket adlarını bilgisayarınızda eşleştirebilir. Görsel sunucuları,
istenen logodan ilgili paketi anlayabilir. Bu dizin üzerinden yeni istekleri
durdurmak için Power Store ayarlarındaki **Paket logolarını indir** seçeneğini
kapatabilirsiniz. Bu seçenek başlangıçta açıktır. Başlamış bir indirme
tamamlanabilir. WinGet’in sağladığı logo bağlantıları ayrı işlenir.
Şifrelenmemiş HTTP bağlantıları da dahil olmak üzere bu bağlantılar kullanılmaya
devam edebilir.

Power Mouse tanıdığı farelerin görsellerini OpenLogi veya jsDelivr üzerinden
indirebilir. İstekte fare modeline özgü görsel yolu kullanılır. Bu istek farenin
seri numarasını içermez.

Çevrimiçi hizmetler IP adresinizi, istediğiniz kaynağı ve standart istek
bilgilerini görebilir. Açtığınız bağlantılar, Windows tanılama hizmetleri ve
üçüncü taraf hizmetleri için ilgili sağlayıcıların ayarları ve gizlilik
bildirimleri geçerlidir.

## Verilerinizi yönetme

Araçları **Ana Sayfa** üzerinden ayrı ayrı kapatabilirsiniz. Zamanlanmış paket
denetimlerini durdurmak için Power Store’u kapatın. Power Store ayarlarından
belirli paket yöneticilerini devre dışı bırakabilir ve denetim sıklığını
değiştirebilirsiniz. Ana pencereyi kapattığınızda PowerKit bildirim alanında
çalışmayı sürdürebilir. Uygulamayı kapatmak için **PowerKit'ten çık** komutunu
seçin.

PowerKit verilerini Windows kullanıcı profilinizdeki `%LOCALAPPDATA%\PowerKit`
klasöründe tutar. Bu dosyalar Windows erişim denetimleriyle korunur. PowerKit
dosyaları ayrıca şifrelemez. Metin eylemlerine veya kurulum seçeneklerine parola
ve benzeri gizli bilgiler girmeyin. Komut çıktılarını kopyalamadan veya
paylaşmadan önce inceleyin.

- `settings.txt` kısayolları, metin eylemlerini, seçtiğiniz program yollarını,
  kayıtlı kurulum seçeneklerini ve diğer tercihlerinizi saklar.
- `media-renamer-history.txt` kurtarma ve geri alma için en fazla 50 işlem
  grubunun kaydını tutar. Bu kayıtlara eski, geçici ve yeni dosya yolları, dosya
  boyutları ve zaman bilgileri dahildir.
- `power-store-history.txt` en fazla 200 işlemin sonucunu ve her işlem için en
  fazla 4 KiB çıktı saklar. Çıktılarda kullanıcı adları ve dosya yolları
  bulunabilir. `power-store-installed.txt` en son paket listesini tutar.
- `icons`, `icon-database.json` ve `mouse-assets` görselleri ve simge dizinini
  önbellekte tutar.

Bu dosyaları Dosya Gezgini’nde inceleyebilirsiniz. İlgili araçtaki **Geçmişi
temizle** komutuyla işlem geçmişini silebilirsiniz. Ad değiştirme geçmişini
sildiğinizde o işlemleri geri alma olanağını kaybedersiniz. PowerKit’ten
çıktıktan sonra veri dosyalarını veya önbellekleri ayrı ayrı silebilirsiniz.
Uygulamayı tekrar kullandığınızda ayar dosyaları ve önbellekler yeniden
oluşabilir. PowerKit’i kaldırdıktan sonra klasör bilgisayarınızda kalabilir.
`Tools` alt klasörünü silmeden önce içeriğini kontrol edin. vcpkg gibi
kurduğunuz yazılımlar burada bulunabilir. Başka konumlara aktardığınız dosyaları
ve diğer programların kayıtlarını ayrıca yönetmeniz gerekir.

## İletişim

Gizlilik sorularınız veya bilgilerinizle ilgili talepleriniz için
[powerkit@pirimera.com](mailto:powerkit@pirimera.com) adresinden Piri Medya’ya
ulaşabilirsiniz. Destek ekibine e-posta gönderdiğinizde alıcı, e-posta
adresinizi, iletinizi ve göndermeyi seçtiğiniz ekleri görür.
