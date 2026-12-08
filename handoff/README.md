# CLAUDARIUM — autonomous development handoff

Bu paket, Claude Code etrafında geliştirilecek canlı, animasyonlu ve modüler bir terminal geliştirme ortamının görev paketidir. İsim çalışma adıdır; daha iyi bir isim bulunursa değiştirilebilir. Uygulama resmi Anthropic ürünü olarak sunulmayacaktır.

## Başlangıç

1. Bu ZIP'i hedef geliştirme klasörüne çıkar. Yeni proje ise boş bir klasör seç; mevcut bir depoda çalışıyorsan önce durumunu kontrol et.
2. Claude Code'u o klasörde aç, kullanıcı tarafından seçilmiş Opus 5.5 / High ile (kurulu sürümdeki gerçek model/effort seçimini doğrula).
3. `SYSTEM_PROMPT.md` içeriğini başlangıç talimatı olarak gönder. Bu paket gerçek sistem mesajını değiştirmez; bir proje görev talimatıdır.
4. Agent önce `specs/` ve `references/` dizinini okuyacak, sonra kurulum, geliştirme, test ve gece vardiyası düzenini kendisi yürütecek.

## Paket içeriği

| Dosya | İçerik |
|---|---|
| SYSTEM_PROMPT.md | Master görev, özerklik, uygulama ve teslim talimatı |
| specs/01_PRODUCT_AND_UX.md | Ürün kapsamı, paneller, grafikler ve etkileşimler |
| specs/02_VISUAL_AND_MOTION.md | Claude kimliği, model karakterleri, animasyon ve görsel kalite |
| specs/03_ENGINEERING.md | Entegrasyon, mimari seçenekler, performans, güvenlik ve test |
| specs/04_OVERNIGHT_PROTOCOL.md | Kesintiye dayanıklı gece vardiyası, checkpoint ve devam mekanizması |
| specs/05_ACCEPTANCE.md | Çalışan teslim, doğrulama ve öncelik sırası |
| references/ | Konuşmadaki beş görsel referans ve açıklamaları |

Referanslar birer ilham kaynağıdır, tasarım şartnamesi değildir. Özellikle örnek maskot/ikon tasarımları nihai asset olarak kullanılmamalıdır. Görsellerdeki model ve görev bilgileri örnektir; ürünün canlı ekranında yalnızca doğrulanmış veriler kullanılmalıdır.
