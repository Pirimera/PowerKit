# PowerStore

[Kullanıcı kılavuzu](README.md) · [English](../power-store.md)

PowerStore yüklü yazılımlarınızı listeler. Kurulum, güncelleme ve kaldırma
işlemlerini bilgisayarınızdaki paket yöneticileriyle yürütür. Yüklü bir
uygulamayı bulmak için tablonun üzerindeki filtre kutusunu kullanın.
Çevrimiçi kataloglarda aramak için **Yeni paket ara…** düğmesini seçin.

## Paket yöneticileri

| Yönetici | Notlar |
| --- | --- |
| WinGet | Windows'ta App Installer ile gelir. `winget` ve `msstore` kaynaklarını destekler |
| Scoop | Scoop'ta kullanılabilen depoları kullanır |
| Chocolatey | Sürüm 2.0 veya üstü gerekir |
| npm, pnpm, Bun, pip, Cargo, .NET Tool | Yalnızca genel olarak kurulan araçları listeler |
| Windows PowerShell, PowerShell 7 | Kurulu modülleri listeler |
| vcpkg | Kurulumlarda ayarladığınız hedef üçlüsünü (triplet) kullanır |

### Eksik paket yöneticisini yükleme

**PowerStore → Ayarlar → Paket yöneticileri** bölümünde kullanmak
istediğiniz yöneticiyi etkinleştirin ve **Yükle**’yi seçin. Açılan pencerede
ek yazılımları ve izinleri gözden geçirin. Yükleyici yönetici izni isteyebilir.

- WinGet eksikse veya eskiyse **Store’u aç**’ı seçip Microsoft Store’da
  App Installer kurulumunu veya güncellemesini tamamlayın. PowerStore
  üç dakika boyunca WinGet’i denetler. Daha sonra yönetici ayrıntılarında
  **Yeniden denetle**’yi kullanabilirsiniz.
- WinGet üzerinden npm ile Node.js LTS, pip ile Python 3.13, Cargo ile
  Rustup ve Rust, .NET araçları için .NET SDK 10 kurulur. PowerShell 7 ve
  Chocolatey de WinGet üzerinden yüklenir. Windows PowerShell, Windows’un
  parçasıdır. Chocolatey 2’den eskiyse **Güncelle** kendi güncelleme komutunu çalıştırır.
- WinGet, pnpm’in bağımsız sürümünü veya Bun çalışma ortamı ile paket
  yöneticisini yükler. İkisi için de ayrıca Node.js kurmanız gerekmez.
- Scoop, hesabınıza resmî betikle kurulur. PowerKit’i yönetici olarak
  çalıştırmayın. vcpkg, Git kullanılarak `%LOCALAPPDATA%\PowerKit\Tools\vcpkg`
  klasörüne kurulur. Bu iki kurulum için PowerShell betiklerine izin verilmiş
  olmalıdır. PowerStore betik çalıştırma ilkenizi değiştirmez.

Microsoft Store dışındaki kurulumları **İşlemler** panelinden takip edebilir
ve iptal edebilirsiniz. PowerStore işlemden sonra algılamayı ve paket
listesini yeniler. Özel program yolu bulunamadığında yolu düzeltin veya
otomatik algılamaya dönün. Elle kurulum bilgileri yönetici ayrıntılarında
yer alır. Yarım kalan bir Scoop kurulumu klasör bırakırsa tekrar denemeden
önce içeriğini inceleyin. PowerStore mevcut kurulum klasörünü silmez.

Kurulumdan sonra bulunamayan her yönetici için ayrı uyarı görünür. Uyarıyı
kapatabilir veya yöneticiyi yeniden denetleyebilirsiniz. Yönetici algılanınca
uyarı silinir. İlk Python yorumlayıcısında pip yoksa PowerStore sırasıyla
`py` ve bağımsız `pip` komutunu dener. Özel yol seçtiyseniz yalnızca onu kullanır.

## Paket tablosu

PowerStore, paket yöneticilerini arka planda denetlerken son kaydedilen
listeyi gösterir. Kayıtlı listeyi inceleyebilir ve filtreleyebilirsiniz.
Paket işlemleri güncel liste gelince açılır. En üstte **Güncellemesi olanlar**, ardından **Yüklü
uygulamalar** yer alır. Başlığın altındaki ince ilerleme çizgisi ve kısa
ileti yenileme durumunu gösterir. Liste değişirken filtreler aynı yerde kalır.
**Son denetim**, son başarılı denetimden beri geçen süreyi gösterir.
Örneğin “5 dakika önce” yazısının üzerine geldiğinizde tam tarih ve saati
görebilirsiniz.
Denetim sürerken bir paket işlemi başarıyla tamamlanırsa PowerStore
listeyi yeniden ister. Önceki yanıt geç gelse bile ekranda güncel sürümü
görmeye devam edersiniz.

| Denetim | Ne yapar |
| --- | --- |
| Filtre kutusu | Yazdıkça yüklü paketleri ada, kimliğe veya kaynağa göre süzer |
| Kaynaklar | Seçtiğiniz bir veya daha fazla kaynaktaki paketleri gösterir |
| Durum | **Tümü**, **Güncelleme var**, **Güncel**, **Yok sayılan ve atlanan** veya **Denetlenemedi** seçeneklerini sunar |
| Kapsam | Yalnızca hesabınız için veya tüm bilgisayar için kurulan paketleri gösterir |
| Sıralama | Ada, paket kimliğine, yüklenme tarihine veya son güncellemeye göre sıralar |
| Yenile | Yöneticilerden güncel listeyi ister |

Dar pencerede kaynak, kapsam ve sıralama seçeneklerine **Filtreler**
menüsünden ulaşabilirsiniz. Bir simgenin üzerine gelerek komutun adını
görebilirsiniz. **Filtreleri temizle** ile tüm listeye dönersiniz.
Filtre kutusu ve geçmiş araması Türkçe harfleri tanır. Örneğin `izmir`
yazarak `İzmir` adını, `ışık` yazarak `IŞIK` adını bulabilirsiniz.
Arapça adları harekesiz de arayabilirsiniz. Paket kimliklerinin yazımı
değişmez.

**Denetlenemedi**, PowerStore'un güncelleme durumunu doğrulayamadığı
paketleri gösterir. Bazı yöneticiler yanıt vermezse diğerlerinden gelen
sonuçları kullanabilirsiniz. Yenileme başarısız olursa önceki liste ekranda
kalır. Ayrıntılar için hata iletisindeki **Geçmiş** düğmesini seçin.
PowerStore, npm, pnpm, Bun veya pip’in güncelleme listesini okuyamazsa
ilgili paketleri **Denetlenemedi** altında gösterir.

## Paket seçme, güncelleme ve kaldırma

Paket seçmek için satırları işaretleyin. Seçmediğiniz paketlerin ve
kaynakların kutuları boş kalır. Tablo başlığındaki çizgi, listedeki
paketlerin bir kısmının seçili olduğunu gösterir. Çizgiye tıklayarak
listedeki tüm paketleri seçebilirsiniz. 500'den fazla eşleşme varsa tabloda
ilk 500 paket görünür. Diğer paketlere ulaşmak için listeyi filtreleyin.

- Filtreyi değiştirince seçimleriniz korunur. “5 seçili · 2 gizli” ifadesi,
  seçtiğiniz beş paketten üçünün listede göründüğü anlamına gelir.
  Komutun yanındaki sayı, görünen paketlerden kaçının işleme uygun olduğunu
  belirtir.
- **Güncelle**, **Güncellemeleri yok say** ve **Kaldır** yalnızca listede
  görünen, seçili ve işleme uygun paketlere uygulanır. Örneğin iki uygulama
  seçip birini filtreyle gizlerseniz kaldırma onayında yalnızca görünen
  uygulama yer alır. **Seçimi temizle** gizli seçimleri de temizler.
- Seçim yokken **Görünenleri güncelle**, listedeki uygun güncellemeleri sıraya
  alır. Tepsi menüsündeki **Tümünü güncelle**, gizli paketler de dahil olmak
  üzere tüm uygun güncellemeleri kapsar.
- Ayrıntıları açmak için paket adını veya **⋯** menüsündeki **Ayrıntıları
  göster** komutunu seçin. Tek bir uygulamayı kaldırmak için **⋯** menüsündeki
  ya da paket ayrıntılarındaki **Kaldır…** komutunu kullanın.
  Kaldırmayı onaylamadan önce paket adlarını, kaynakları, kimlikleri,
  yüklü sürümleri ve varsa kurulum kapsamlarını gözden geçirin. Vazgeçerseniz
  sıraya işlem eklenmez. Microsoft Store uygulamaları ve PowerKit buradan
  kaldırılamaz.

PowerStore, sıra pakete geldiğinde yüklü sürümü ve kurulum kapsamını
yeniden denetler. Bunlardan biri değişmişse eski onay geçersiz olur.
Yeniden onay istenirse değişikliği inceleyin. Varsayılan kurulum kapsamı,
hangi kopyanın kaldırılacağını belirlemez. PowerStore hangi kopya üzerinde
işlem yapacağını belirleyemezse listeyi yenileyip tekrar deneyin.

Kaldırma onayında komut satırıyla çalışan yöneticinin program yolu da
görünür. Yolu değiştirir veya yöneticiyi devre dışı bırakırsanız o
yöneticinin bekleyen işlemleri iptal edilir. İşlemleri güncel listeden
yeniden seçin. Programın veya Python ortamının değiştiği algılanırsa eski
onayla işlem yapılmaz. PowerShell yalnızca onayladığınız sürümü kaldırır.

**Doğrulanmadı** etiketi, paketi Microsoft Store'un yönetip yönetmediğinin
belirlenemediğini gösterir. Tekrar denetlemek için **Yenile** düğmesini
seçin. Bu durum açıklığa kavuşana kadar paketi PowerStore üzerinden
güncelleyemez veya kaldıramazsınız.

## Yeni yazılım bulma ve kurma

1. **Yeni paket ara…** düğmesini seçin. Yüklü uygulamaların üzerinde bir
   panel açılır. Daha fazla alan için **Paneli genişlet** düğmesini kullanın.
   Dar pencerede panel çalışma alanının tamamını kaplar.
2. Ad veya paket kimliği girin, isterseniz bir kaynak seçin ve **Enter**
   tuşuna basın ya da **Ara** düğmesini seçin. Yüklü listeye uyguladığınız
   filtreler bu aramayı etkilemez.
3. Ayrıntıları aynı panelde görmek için paket adını seçin. **Arama
   sonuçlarına dön** düğmesiyle sorgunuza, kaynağınıza ve seçimlerinize
   dönersiniz. Yeni bir arama başlatınca önceki arama iptal edilir,
   sonuçları ve seçimleri temizlenir. Sıraya aldığınız kurulumlar devam eder.
4. Tek paket için **Kur** düğmesini seçin. Birden fazla paket için
   istediklerinizi işaretleyip **Seçilenleri kur** düğmesini seçin. Paneli
   kapattığınızda yüklü uygulamalar listesine dönersiniz. Sıraya alınan
   işlemler devam eder.

Bazı kaynaklar yanıt vermese de diğerlerinin sonuçlarını görebilirsiniz.
Başarısız istekleri incelemek için hata iletisindeki **Geçmiş** düğmesini
seçin. Yüklü olmayan bir paket bulunamazsa başka bir ad veya kaynak deneyin.

### npm, pnpm ve Bun arasında seçim yapma

Birden fazla yönetici aynı JavaScript paketini bulursa paket tek satırda
görünür. Tekli veya toplu kurulumda kullanılacak yöneticiyi o satırdaki
**Kurulum yöneticisi** listesinden seçin. Paket zaten yüklüyse ilk olarak
onu yükleyen yönetici seçili gelir. Seçtiğiniz yöneticiyi devre dışı
bırakırsanız ilgili paketin işareti kaldırılır.

Aramaya pnpm veya Bun dâhilse arama metni herkese açık npm kataloğuna
gönderilir. Kaynağı değiştirdiğinizde arama alanının altındaki bilgi de
güncellenir. Yalnızca npm için yapılandırdığınız katalogda arama yapmak
istiyorsanız kaynak olarak **npm**’i seçin. Paket ayrıntıları ve kurulum
için seçtiğiniz yöneticinin kendi ayarları kullanılır.

PowerStore yalnızca genel olarak kurulan araçları yönetir. Proje
bağımlılıklarını değiştirmez. Farklı yöneticilerle kurulan kopyalar ayrı
satırlarda görünür. Güncelleme, kaldırma, dışa ve içe aktarma işlemlerinde
her kopyanın yöneticisi korunur. PowerStore, pnpm’in genel komut klasörünü
yalnızca başlattığı pnpm işleminin PATH değişkenine ekler. Araçları
terminalde çalıştırmak için bu klasörü terminalin PATH değişkenine eklemeniz
gerekebilir.

## Paket ayrıntıları ve kurulum seçenekleri

Kaynak, sürümler ve varsa yayımcı, açıklama, lisans ve ana sayfa bilgilerini
görmek için paket adını seçin. Paketin kurulumunda ve sonraki
güncellemelerinde kullanılacak tercihleri belirlemek için **Kurulum
seçenekleri** bölümünü genişletin.

| Seçenek | Destekleyen yöneticiler |
| --- | --- |
| Kapsam (Bu kullanıcı veya Tüm kullanıcılar), Mimari | WinGet |
| Sürüm | WinGet, Scoop, Chocolatey, pip |
| Yükleyiciye iletilecek ek parametreler | WinGet, Chocolatey |

Buradaki mimari seçimi, kurulumda kullanmak istediğiniz mimariyi belirtir.
Tercihlerinizi saklamak için **Kaydet** düğmesini seçin. Hemen uygulamak
için **Kaydet ve kur** veya **Kaydet ve güncelle** düğmesini kullanın.
Geçersiz değer girerseniz düzenlemeleriniz panelde kalır ve siz değeri
düzeltene kadar işlem başlamaz.

## Güncellemeler

npm, pnpm ve Bun paketlerinde aynı sürümün kararlı yayını ön sürümden
yenidir. Örneğin `1.0.0-rc.1` yüklüyken `1.0.0` güncelleme olarak görünür.
Karşılaştırılamayan sürümler **Denetlenemedi** altında kalır.

PowerStore ilk denetimi PowerKit başladıktan bir dakika sonra yapar.
Sonraki denetimler belirlediğiniz aralıkla yapılır. Tepsi menüsünde
güncelleme sayısını görebilirsiniz. Yeni güncellemeler için bildirimleri
açabilirsiniz. **PowerStore güncellemeleri kendiliğinden kurmaz.**

| Komut | Etkisi |
| --- | --- |
| Bu sürümü atla | Önerilen sürümü gizler. Daha yeni bir sürüm yeniden önerilebilir |
| Güncellemeleri yok say | **Yok saymayı bırak** komutunu seçene kadar bu paketin güncellemelerini gizler |

## İşlemler

Başlıktaki **İşlemler** düğmesini veya canlı işlem özetini seçin.
İşlem yokken doğrudan geçmişi görürsünüz.

- İşlemler sırayla yürütülür. Panelin üstünde devam eden işlemin ilerlemesini
  izleyebilir veya **İşlemi iptal et** düğmesini kullanabilirsiniz.
- Kuyrukta başka paketler varsa **Bekleyenler** bölümünü genişletin. Tek bir
  paket için **Kuyruktan çıkar** komutunu seçin. **Bekleyenleri iptal et**,
  devam eden işlemi etkilemeden sırada bekleyen tüm işlemleri iptal eder.
- **Geçmiş** son 200 işlemi saklar. Kayıtlar kaydırdıkça görüntülenir.
  Paket adı veya kimliğiyle arama
  yapabilir, işlem türüne ve sonuca göre filtreleyebilirsiniz. Kayıtlı metni
  okumak veya kopyalamak için **İşlem çıktısı** bölümünü açın. Her kayıtta
  en fazla 4 KiB çıktı saklanır. Kısaltılan çıktılar işaretlenir. Aynı
  dakika içinde aynı hatayı veren iki denemenin çıktılarını ayrı ayrı
  açabilirsiniz. Yenileme ve katalog araması hataları o oturum boyunca görünür.

Hata iletisi siz **×** düğmesiyle kapatana kadar başlığın altında kalır.
Yanındaki **Geçmiş** düğmesi ilgili kaydı açar. **Tüm geçmişi göster** ile
tüm kayıtlara dönebilirsiniz.

PowerStore kayıtlı geçmişi okuyamazsa mevcut dosyayı korur. Geçmişi veya
yüklü uygulamalar listesini kaydederken oluşan hataları paket işleminin
sonucundan ayrı bildirir. İşlemi tekrarlamadan önce listeyi yenileyip
yüklü sürümü denetleyin.

Başarısız bir işlem için **Yeniden dene** düğmesini seçin. PowerStore paketi
ve kaynağı yeniden denetler. Onaylamadan önce geçerli kurulum seçeneklerini
gözden geçirin. Kaldırma işlemini de yeniden onaylamanız gerekir. İşlem
kullanılamıyorsa listeyi yenileyin ve yöneticinin açık olduğunu denetleyin.

Yükleyici kendi penceresinde yönetici izni isteyebilir. PowerStore yönetici
izni olmadan çalışır. İptal isteği, yükleyicinin o anki adımı bittikten
sonra etkili olabilir.

## Ayarlar

Dişli düğmesiyle **PowerStore ayarları** panelini açın.

| Ayar | Ne yapar |
| --- | --- |
| Paket yöneticileri | Yöneticileri listeleme, arama ve güncelleme denetimi için açıp kapatır. Yöneticinin yanındaki okla kullanılacak programı, WinGet için varsayılan kapsam ve mimariyi veya vcpkg için varsayılan hedef üçlüsünü seçebilirsiniz |
| Güncelleme denetimi sıklığı | 15 dakikadan 7 güne kadar ayarlanabilir |
| Güncelleme bildirimleri | Yeni güncellemeler için bildirim gösterir |
| Kompakt satırlar | Paket satırları arasındaki boşluğu azaltır |
| Paket kimliklerini göster, Tarihleri göster | Satırlardaki ek bilgilerin görünürlüğünü ayarlar |
| Paket logolarını indir | Eksik logoları UniGetUI simge veritabanından indirir. Varsayılan olarak açıktır ve ağ bağlantısı gerektirir |
| Yok sayılan paketler, Atlanan sürümler | Bu listelerden paket veya sürüm çıkarmanızı sağlar |
| Dışa aktar, İçe aktar | Kurulu paketleri dosyaya kaydeder veya dosyadan seçtiğiniz paketleri kurar |

PowerStore yeniden başlatıldığında görünüm tercihlerinizi hatırlar.
Açık paneller, aramalar, seçimler ve bekleyen işlemler geçicidir.

**Paket logolarını indir** seçeneğini kapattığınızda simge veritabanından
gelen logolar hemen gizlenir. Bu veritabanı için bekleyen indirmeler durur.
Başlamış bir indirme tamamlanabilir. Yerel simgeler ve WinGet'in sağladığı
logo bağlantıları kullanılmaya devam eder.

## Dışa ve içe aktarma

Dışa aktarılan dosya `winget export` biçimindedir. `winget import` bu
dosyadaki WinGet kayıtlarını okuyabilir. Diğer yöneticilerin paketleri ve
kurulum seçenekleriniz ayrı bir bölümde saklanır. Yalnızca bir yöneticinin
yeniden kurabileceği paketler dışa aktarılır. Bir paket yöneticisi hata
bildirirse dosya eksik olabilir. Uyarıyı inceleyin ve yönetici yeniden
yanıt verdiğinde dışa aktarmayı tekrarlayın.

İçe aktarırken seçenekleri gözden geçirip yalnızca kurmak istediğiniz
paketleri işaretli bırakın. PowerStore atlanan kayıtları bildirir.
PowerKit bölümünün biçim sürümü desteklenmiyorsa içe aktarma durur.
Zaten yüklü paketleri, kullanılamayan yöneticileri ve geçersiz seçenekleri
önizlemede görebilirsiniz. Seçtiğiniz uygun paketleri kurabilirsiniz.

PowerStore en fazla 512 paket için seçenek saklar. Yeni bir kayıt bu sınırı
aşacaksa paket, istediğiniz seçeneklerle önizlemede kalır. Kaydetme
başarısız olursa seçimlerinizi kaybetmeden yeniden deneyebilirsiniz.

## Bilmekte fayda var

- `local` olarak listelenen yazılımların bilinen bir güncelleme kaynağı yoktur.
- **Store’da güncelle** komutu, Store uygulamaları için Microsoft Store'un
  güncellemeler sayfasını açar. PowerKit de güncellemelerini Microsoft
  Store üzerinden alır.
- WinGet eksik veya eskiyse Microsoft Store'dan **App Installer**'ı kurun
  veya güncelleyin.
- PowerStore, Cargo, .NET Tool, vcpkg ve PowerShell paketlerinin
  güncellemelerini denetleyemez.

Satır ve kaynak seçimi, WinUI penceresinde örnek verilerle açık ve koyu
temada denendi. Panel, filtreler, onaylar, yeniden deneme ve görünüm
tercihleri farklı pencere boyutlarında, dillerde ve metin ölçeklerinde
henüz elle denenmedi. Bu akışlarla gerçek paket değişiklikleri, `msstore` kaynağından
kurulum, yönetici izni isteyen yükleyiciler, Chocolatey ve vcpkg de henüz
elle doğrulanmadı.
Kuyrukta beklerken değişen kurulumlar, dosya hataları, içe aktarma sınırı
ve logo tercihleri örnek verilerle sınandı. Bu değişiklikler gerçek paket
yöneticileri ve indirmelerle henüz elle denenmedi.

Paket yöneticisi kurulum ekranları ve işlem sırası örnek verilerle sınandı.
Gerçek yönetici kurulumu, yönetici izni ve Microsoft Store’a geçiş elle denenmedi.

pnpm ve Bun ile ayrı test klasörlerinde örnek paketler güncellendi.
Eski sürüm için verilen kaldırma onayı reddedildi. Güncel sürüm onayıyla
kaldırma tamamlandı. Python ortamı değişikliği ve PowerShell sürüm seçimi
örnek verilerle sınandı. Gerçek PowerShell modülü kaldırılmadı.
Yönetici seçimi ve toplu kurulumun hedefleri örnek verilerle sınandı.
WinUI üzerinden kurulumun tüm adımları henüz elle denenmedi.
