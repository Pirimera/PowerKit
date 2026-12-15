# AlwaysOn

[Kullanıcı kılavuzu](README.md) · [English](../always-on.md)

AlwaysOn uzun bir indirme, sunum veya derleme sırasında Windows'u uyanık
tutar. **Ekranı da açık tut** seçeneğini açmadığınız sürece ekran kapanabilir.

## Başlatma ve durdurma

**Always On** sayfasında bir kip seçin. Üstteki kartta etkin kipi, güç
kaynağını, varsa pil yüzdesini ve ekranın açık tutulup tutulmadığını
görebilirsiniz. Süreli oturumlarda kalan süre ve yerel bitiş saati de
gösterilir. Windows'un normal güç ayarlarına dönmek için **Durdur**'u seçin.

| Kip | Kullanım |
| --- | --- |
| Süresiz | Siz durdurana kadar bilgisayarı uyanık tutar. |
| Hazır süreler | Başlangıçta 30 dakika, 1 saat ve 2 saat seçenekleri vardır. **Hazır süreler (dk)** alanına 1 ile 5999 arasında üç farklı tam sayı girebilirsiniz. Sayfadaki ve tepsideki seçenekler değişir, çalışan zamanlayıcı aynı saatte biter. |
| Özel süre | 1 dakika ile 99 saat 59 dakika arasında bir süre seçin. Varsayılan süre 4 saattir. Özel süre çalışırken değeri değiştirirseniz geri sayım o andan itibaren baştan başlar. |
| Belirli bir zamana kadar açık tut | Saati ve isterseniz tarihi seçip **Başlat**'a basın. Bu kip çalışırken kartta **Etkin** yazar. |
| Uygulama çalıştıkça açık tut | Önce uygulamanın penceresine tıklayın, sonra **Son uygulamaya bağla**'yı seçin. Etkin kartta uygulamanın adı görünür. AlwaysOn beş saniyede bir işlemin sona erip ermediğini denetler. |

Tepsideki **Always On** menüsünden de süreli veya süresiz oturum
başlatabilir, bir uygulamaya bağlanabilir ya da oturumu durdurabilirsiniz.
Belirlediğiniz bitiş saati menüde görünür. **Ana Sayfa**'da aracı devre dışı
bırakmak oturumu durdurur ve komut satırı dahil her yerden yeni oturum
başlatılmasını engeller. Yeniden başlatmak için aracı aynı yerden etkinleştirin.

### Kısayol

**Win+Ctrl+Shift+A** etkin oturumu durdurur. Tekrar bastığınızda süreli
oturum, uzatmalar hariç ilk seçtiğiniz süreyle baştan başlar. Özel süre
için güncel kayıtlı değer kullanılır. Komut satırından verdiğiniz süre aynen
korunur ve kayıtlı özel sürenizi değiştirmez.

Kısayol, belirli bir bitiş saatini veya uygulama bağlantısını yeniden
başlatmaz. Bu durumlarda PowerKit'i açtığınızdan beri en son kullandığınız
süreli ya da süresiz kipi başlatır. Henüz böyle bir seçim yapmadıysanız
süresiz oturum açar. Tuşları **Aç/kapat kısayolu** alanından değiştirebilirsiniz.

## Süre uzatma ve bildirimler

- Oturum kartında **15**, **30** veya **60** dakika ekleyebilirsiniz.
  **Uzatma süresi (dk)** bu üç değerden farklıysa kartta o seçenek de
  görünür. Eklenen süre mevcut bitiş saatini ileri alır.
- **Bitmeden önce uyar** varsayılan olarak açıktır. **Bitişten önce uyar (dk)**
  alanına 1 ile 60 arasında bir değer girin. Varsayılan 5 dakikadır.
  Başlangıç süresi bu değere eşit veya daha kısa olan oturumda uyarı çıkmaz.
- Bildirime tıklamak veya tepsiden uzatma komutunu seçmek **Uzatma süresi (dk)**
  kadar zaman ekler. Varsayılan 30 dakikadır. 1 ile 5999 arasında bir tam
  sayı seçebilirsiniz. Oturumu durdurduğunuzda, değiştirdiğinizde veya
  uzattığınızda eski uyarı geçersiz olur. Yeni bitiş saati için tekrar uyarı
  alabilirsiniz.
- Bildirim almak için **Ayarlar** > **Sistem tepsisi simgesini göster**
  seçeneğini açın. Tepsi kullanılamıyorsa bildirim gönderilmez. Sayfadaki
  düğmeleri tepsi simgesi gizliyken de kullanabilirsiniz.

## Güç koşulları, uyku ve yerel saat

- **Yalnızca prizdeyken** açıksa oturum pilde başlamaz ve fişi çekince
  durur. **Pil şu seviyenin altına düşünce durdur** seçeneğini %10'luk
  adımlarla %90'a kadar ayarlayabilirsiniz. 0 sınırı kapatır. Sınır prizde
  uygulanmaz. Oturum güç koşulları nedeniyle, süre dolduğunda veya izlenen
  uygulama kapandığında durursa nedeni kartta görünür.
- Bilgisayarı kilitlediğinizde Windows uyanık kalır, ekran kapanabilir.
  **Ekranı da açık tut** seçiliyse ve oturum sürüyorsa kilidi açtığınızda
  ekran yeniden açık tutulur.
- AlwaysOn yalnızca hareketsizlikten kaynaklanan uykuyu engeller.
  Bilgisayarı kendiniz uyutabilir, kapağı kapatabilir ve ekran koruyucu
  kullanabilirsiniz. Uykuda geçen süre geri sayıma dahildir. Bilgisayar
  uyandığında bitiş saati, izlenen uygulama ve güç koşulları yeniden
  denetlenir.
- Tarih seçmezseniz girdiğiniz saatin bir sonraki gelişi esas alınır.
  Geçmiş bir saat genellikle yarın anlamına gelir. Tarih seçtiyseniz bitiş
  gelecekte olmalıdır. Yaz saati geçişinde atlanan bir saat seçilemez.
  Bir saat iki kez yaşanıyorsa henüz geçmemiş olan ilk saat kullanılır.
- Sistem saati veya saat dilimi değişse de belirlediğiniz yerel bitiş
  tarihi ve saati korunur. Bu saat geçmişte kalırsa veya yeni saat diliminde
  geçerli değilse oturum biter. Geri sayımla çalışan oturumların süresi
  değişmez.

## Komut satırından

Her seferinde tek istek gönderin. Yerel saati 24 saat düzeninde `HH:MM`
veya `YYYY-MM-DDTHH:MM` biçiminde girin.

```powershell
powerkit --always-on on              # süresiz
powerkit --always-on 90              # 90 dakika
powerkit --always-on-until 18:30     # bir sonraki 18.30'a kadar
powerkit --always-on-until 2030-06-15T18:30
powerkit --always-on-pid 1234        # 1234 numaralı işlem çalıştıkça
powerkit --always-on-parent          # bu komutu başlatan üst işlem çalıştıkça
powerkit --always-on off
```

Dakika cinsinden süre için pozitif bir tam sayı girin. 5999'dan büyük
süreler 5999 dakika ile sınırlandırılır. Üst işlem, terminalde kullandığınız
komut yorumlayıcısı olabilir. İzlenen işlem sona erince AlwaysOn durur,
PowerKit çalışmaya devam eder.

Komut PowerKit'i arka planda başlatır veya isteği çalışan kopyaya gönderir.
Başarılı iletim, isteğin sıraya alındığını gösterir. Güç koşulları ve işlemin
izlenebilirliği istek uygulanırken denetlenir. Komut geçersizse, araç devre
dışı olduğu için başlatma engellenirse veya istek iletilemezse hata
bildirilir. Araç devre dışıyken de `--always-on off` komutunu kullanabilirsiniz.

## PowerKit neleri hatırlar?

PowerKit tercihlerinizi kaydeder. Açılışta yeni bir oturum istemediğiniz
sürece AlwaysOn kapalı başlar. Eski zamanlayıcı, uygulama bağlantısı, bitiş
saati veya kısayolun son kullandığı kip geri yüklenmez. Güç isteğini
denetlemek için yönetici olarak açtığınız terminalde `powercfg /requests`
komutunu çalıştırıp **PowerKit AlwaysOn** adını arayın.

Bu değişiklikte gerçek uyku ve uyanma, fişi çekme, pilin azalması, ekranı
kilitleme ve kilidi açma, bildirim teslimi ve etkin oturum sırasında Store
güncellemesi elle doğrulanmadı.
