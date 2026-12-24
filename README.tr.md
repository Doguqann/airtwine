<div align="center">

<img src="docs/icon.png" width="96" alt="">

# Airtwine

**Android telefonun ve Windows bilgisayarın tek cihaz gibi çalışsın.**

[İndir](https://github.com/Doguqann/airtwine/releases/latest) · [Neler yapar](#neler-yapar) · [Gizlilik](#gizlilik) · [English](README.md)

<img src="docs/pc.png" alt="Airtwine'ın bilgisayardaki penceresi">

</div>

Dosya gönder, mesaja yanıt ver, linke kaldığın yerden bak. Airtwine iki cihazı evde de dışarıda da doğrudan birbirine bağlar, hesap açtırmaz.

## Neler yapar

- **Her şeyi gönderir.** Dosya, fotoğraf, link, yazı ve pano, iki yönde. Yarım kalan aktarım kaldığı yerden sürer.
- **Telefonunu bilgisayara getirir.** Yanıt yazabildiğin bildirimler, SMS'ler, fotoğraflar ve dosyalar. Arayanı görür, açar ya da reddedersin. Aramanın sesi telefonda kalır.
- **Bilgisayarı uzaktan yönetir.** Telefon dokunmatik yüzey, klavye, sunum kumandası ve kendi seçtiğin butonlardan bir panel olur.
- **Kâğıdı tarar.** Telefon sayfayı bulur, düzeltir ve PDF olarak gönderir. Bilgisayar basılı sayfayı internetsiz, gerçek yazıya çevirir.
- **Ortak kutu tutar.** Notlar, linkler ve dosyalar bütün cihazlarında aynıdır.
- **Küçük işleri de halleder.** Kayıp telefonu çaldırma, iki yönde müzik kontrolü, bilgisayarın sesini telefondan sıkıştırılmış ya da sıkıştırılmamış dinleme, pil uyarısı ve iki cihazda birden odak süresi.

<div align="center">
<img src="docs/phone-home.png" width="30%" alt="Telefon uygulamasının ana ekranı">
&nbsp;
<img src="docs/phone-touchpad.png" width="30%" alt="Dokunmatik yüzey olarak telefon">
&nbsp;
<img src="docs/phone-buttons.png" width="30%" alt="Telefondaki buton paneli">
</div>

## Başla

1. [Son sürümden](https://github.com/Doguqann/airtwine/releases/latest) iki dosyayı indir.

   | Cihaz | Dosya |
   |---|---|
   | Windows 10 ya da 11, 64 bit | `Airtwine-windows-x64.exe` |
   | Android 10 ve üstü | `Airtwine-android-arm64.apk` |
   | İlkini kabul etmeyen eski telefonlar | `Airtwine-android-arm32.apk` |

2. İkisini de kur. Airtwine mağazada olmadığı için Windows ve Android tanımadığını söyleyip uyarır.
3. Bilgisayarda **Cihaz ekle**'ye bas, çıkan kodu telefonla okut.

Bildirimler ve mesajlar gibi izin isteyen her şey, telefondaki Ayarlar'dan izin verene kadar kapalıdır. Uygulama telefonun ya da Windows'un dili Türkçeyse Türkçe, değilse İngilizce açılır. Dili Ayarlar'dan değiştirebilirsin.

> [!NOTE]
> Airtwine yeni bir uygulama. Şimdiye kadar Galaxy A32, Windows 11 ve sanal bir Android telefonla kullanıldı, başka cihazlarda sorun çıkabilir. Bulursan [yaz](https://github.com/Doguqann/airtwine/issues).

## Gizlilik

- **Hesap, izleme ve reklam yok.**
- **Uçtan uca şifreli.** Cihazlar QR kodla eşleşir ve yalnız birbiriyle konuşur.
- **Mümkün olduğunca doğrudan.** Aynı ağdayken gönderdiklerin o ağdan çıkmaz. İki ağ cihazların birbirine ulaşmasına izin vermezse [iroh](https://github.com/n0-computer/iroh)'un herkese açık aktarıcıları şifreli veriyi iletir, içini okuyamaz.
- **Dışarı çıkan tek şey.** Cihazlar birbirini her yerden bulabilsin diye açık anahtarlarını ve kullandıkları aktarıcıyı iroh'un adres sunucularına yazar, evdeyken de. Adın, dosyaların ve mesajların buna dahil değildir.
- **Neyin paylaşılacağını sen seçersin.** Telefon yalnız seçtiğin klasörleri görür, onları değiştiremez ve açmak için ekran kilidini ister.

## Lisans

[GPL-3.0](LICENSE). Kendin derlemek istersen adımlar [İngilizce sayfada](README.md#build-it-yourself). Simgeler [Phosphor](https://phosphoricons.com) (MIT), yazı tipi [Figtree](https://github.com/erikdkennedy/figtree) (OFL). Sıkıştırılmış ses [Opus](https://opus-codec.org) (BSD) ile gelir.
