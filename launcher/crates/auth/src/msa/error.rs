//! Everything that can go wrong in the Microsoft -> Xbox -> Minecraft chain, with the text the
//! launcher shows for it (English and Turkish). Messages never contain tokens.

/// XSTS `XErr` codes (Xbox Live). Reference: wiki.vg / Microsoft's Xbox docs.
pub const XERR_NO_XBOX_ACCOUNT: u64 = 2_148_916_233;
pub const XERR_BANNED: u64 = 2_148_916_227;
pub const XERR_REGION: u64 = 2_148_916_235;
pub const XERR_ADULT_VERIFICATION: u64 = 2_148_916_236;
pub const XERR_ADULT_VERIFICATION_2: u64 = 2_148_916_237;
pub const XERR_CHILD: u64 = 2_148_916_238;
pub const XERR_TERMS: u64 = 2_148_916_234;
pub const XERR_GUARDIAN: u64 = 2_148_916_229;

/// Where the guide for under-18 accounts lives (Minecraft help centre).
pub const FAMILY_HELP_URL: &str = "https://account.microsoft.com/family";

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MsaError {
    #[error("Microsoft sign-in is not configured in this build")]
    NotConfigured,
    #[error("network: {0}")]
    Network(String),
    #[error("the sign-in was cancelled")]
    Cancelled,
    #[error("the code expired before it was entered")]
    CodeExpired,
    #[error("the sign-in was declined on the Microsoft page")]
    Declined,
    /// The Microsoft app registration is wrong (not a public client, wrong audience, unknown id).
    #[error("Microsoft rejected this app: {0}")]
    BadClient(String),
    /// The refresh token no longer works (expired after ~90 idle days, password change, revoked).
    #[error("the saved Microsoft sign-in has expired")]
    SignInAgain,
    #[error("Microsoft answered {status}: {code}")]
    Microsoft { status: u16, code: String },
    #[error("Xbox Live answered {0}")]
    Xbox(u16),
    #[error("Xbox Live refused the account (XErr {0})")]
    XErr(u64),
    /// Mojang has not (yet) allowed this Microsoft app to use the Minecraft API.
    #[error("Mojang has not approved this app registration yet")]
    AppNotApproved,
    #[error("Minecraft services answered {status}")]
    Minecraft { status: u16 },
    #[error("too many sign-in attempts; wait a minute")]
    RateLimited,
    #[error("this Microsoft account does not own Minecraft: Java Edition")]
    NoGame,
    #[error("this account has no Minecraft profile yet")]
    NoProfile,
    #[error("unexpected answer from {0}")]
    BadReply(&'static str),
    #[error("secure storage: {0}")]
    Store(String),
}

/// A message for the UI: a short title and what to do about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserMessage {
    pub title: String,
    pub body: String,
}

fn m(tr: bool, en: (&str, &str), tr_text: (&str, &str)) -> UserMessage {
    let (t, b) = if tr { tr_text } else { en };
    UserMessage { title: t.to_owned(), body: b.to_owned() }
}

impl MsaError {
    /// True when the user has to sign in again (the account is kept, marked "sign in again").
    pub fn needs_sign_in(&self) -> bool {
        matches!(self, MsaError::SignInAgain)
    }

    pub fn user_message(&self, tr: bool) -> UserMessage {
        match self {
            MsaError::NotConfigured => m(
                tr,
                ("Microsoft sign-in is not configured in this build", "This Vesper build has no Microsoft app id yet. Use the account from the Modrinth App for now."),
                ("Bu sürümde Microsoft girişi ayarlı değil", "Bu Vesper sürümünde henüz Microsoft uygulama kimliği yok. Şimdilik Modrinth App'teki hesabı kullan."),
            ),
            MsaError::Network(e) => {
                let mut u = m(
                    tr,
                    ("Could not reach the sign-in servers", "Check the internet connection and try again."),
                    ("Giriş sunucularına ulaşılamadı", "İnternet bağlantısını kontrol edip tekrar dene."),
                );
                u.body = format!("{} ({e})", u.body);
                u
            }
            MsaError::Cancelled => m(tr, ("Sign-in cancelled", "Nothing was saved."), ("Giriş iptal edildi", "Hiçbir şey kaydedilmedi.")),
            MsaError::CodeExpired => m(
                tr,
                ("The code expired", "Codes are valid for 15 minutes. Start again and enter the new code on microsoft.com/link."),
                ("Kodun süresi doldu", "Kodlar 15 dakika geçerli. Baştan başla ve yeni kodu microsoft.com/link sayfasına gir."),
            ),
            MsaError::Declined => m(
                tr,
                ("Sign-in declined", "The request was turned down on the Microsoft page. Start again if that was a mistake."),
                ("Giriş reddedildi", "İstek Microsoft sayfasında reddedildi. Yanlışlıkla olduysa baştan başla."),
            ),
            MsaError::BadClient(detail) => {
                let mut u = m(
                    tr,
                    ("Microsoft rejected this Vesper build", "The Microsoft app behind this build is not set up for personal accounts with device sign-in. This needs a fix on the Vesper side, not on your account."),
                    ("Microsoft bu Vesper sürümünü reddetti", "Bu sürümün Microsoft uygulaması kişisel hesaplar ve cihaz girişi için ayarlanmamış. Bu senin hesabınla değil, Vesper tarafıyla ilgili."),
                );
                u.body = format!("{} ({detail})", u.body);
                u
            }
            MsaError::SignInAgain => m(
                tr,
                ("Sign in again", "The saved Microsoft sign-in has expired (unused for about 90 days, or the password changed). Sign in again on the Accounts page; your other accounts keep working."),
                ("Tekrar giriş yap", "Kayıtlı Microsoft girişinin süresi doldu (yaklaşık 90 gün kullanılmadı ya da şifre değişti). Hesaplar sayfasından tekrar giriş yap; diğer hesapların çalışmaya devam eder."),
            ),
            MsaError::Microsoft { status, code } => {
                let mut u = m(tr, ("Microsoft sign-in failed", "Try again in a minute."), ("Microsoft girişi başarısız", "Bir dakika sonra tekrar dene."));
                u.body = format!("{} ({status} {code})", u.body);
                u
            }
            MsaError::Xbox(status) => {
                let mut u = m(tr, ("Xbox Live sign-in failed", "Xbox Live did not answer as expected. Try again in a minute."), ("Xbox Live girişi başarısız", "Xbox Live beklenen yanıtı vermedi. Bir dakika sonra tekrar dene."));
                u.body = format!("{} (HTTP {status})", u.body);
                u
            }
            MsaError::XErr(code) => xerr_message(*code, tr),
            MsaError::AppNotApproved => m(
                tr,
                ("Waiting for Mojang's approval", "Your Microsoft and Xbox sign-in worked, but Mojang has not approved Vesper for Minecraft sign-in yet. Mojang reviews every new launcher first; Vesper has applied. Trying again will not help before then. Until then, use the account from the Modrinth App."),
                ("Mojang onayı bekleniyor", "Microsoft ve Xbox girişin çalıştı, ama Mojang Vesper'in Minecraft girişini henüz onaylamadı. Mojang her yeni launcher'ı önce inceliyor; Vesper başvurdu. O zamana kadar tekrar denemek işe yaramaz. O zamana kadar Modrinth App'teki hesabı kullan."),
            ),
            MsaError::Minecraft { status } => {
                let mut u = m(tr, ("Minecraft sign-in failed", "Minecraft's servers did not accept the sign-in. Try again in a minute."), ("Minecraft girişi başarısız", "Minecraft sunucuları girişi kabul etmedi. Bir dakika sonra tekrar dene."));
                u.body = format!("{} (HTTP {status})", u.body);
                u
            }
            MsaError::RateLimited => m(
                tr,
                ("Too many attempts", "Minecraft's servers asked to slow down. Wait a minute, then try again."),
                ("Çok fazla deneme", "Minecraft sunucuları yavaşlamamızı istedi. Bir dakika bekleyip tekrar dene."),
            ),
            MsaError::NoGame => m(
                tr,
                ("This account does not own Minecraft", "The Microsoft account signed in fine, but it has no Minecraft: Java Edition licence (or Game Pass). Sign in with the account you bought the game on."),
                ("Bu hesapta Minecraft yok", "Microsoft hesabıyla giriş yapıldı ama hesapta Minecraft: Java Edition lisansı (ya da Game Pass) yok. Oyunu satın aldığın hesapla giriş yap."),
            ),
            MsaError::NoProfile => m(
                tr,
                ("No Minecraft profile yet", "The account has no player name yet. Open minecraft.net (or the official launcher) once, pick a name, then sign in again."),
                ("Henüz Minecraft profili yok", "Hesabın henüz bir oyuncu adı yok. minecraft.net'i (ya da resmi launcher'ı) bir kez açıp ad seç, sonra tekrar giriş yap."),
            ),
            MsaError::BadReply(who) => {
                let mut u = m(tr, ("Unexpected answer", "A sign-in server answered in a way Vesper does not understand. Try again later."), ("Beklenmeyen yanıt", "Bir giriş sunucusu Vesper'in anlamadığı bir yanıt verdi. Daha sonra tekrar dene."));
                u.body = format!("{} ({who})", u.body);
                u
            }
            MsaError::Store(e) => {
                let mut u = m(
                    tr,
                    ("Could not save the sign-in", "The system's secure storage refused the tokens."),
                    ("Giriş kaydedilemedi", "Sistemin güvenli depolaması anahtarları kabul etmedi."),
                );
                u.body = format!("{} ({e})", u.body);
                u
            }
        }
    }
}

fn xerr_message(code: u64, tr: bool) -> UserMessage {
    match code {
        XERR_NO_XBOX_ACCOUNT => m(
            tr,
            ("No Xbox account yet", "This Microsoft account has never been used with Xbox. Sign in once at xbox.com (or minecraft.net) to create the Xbox profile, then try again."),
            ("Henüz Xbox hesabı yok", "Bu Microsoft hesabı Xbox'ta hiç kullanılmamış. Xbox profilini oluşturmak için bir kez xbox.com'a (ya da minecraft.net'e) giriş yap, sonra tekrar dene."),
        ),
        XERR_REGION => m(
            tr,
            ("Xbox Live is not available in this region", "The account's country or region is not supported by Xbox Live. Minecraft sign-in cannot work for it."),
            ("Xbox Live bu bölgede yok", "Hesabın ülkesi/bölgesi Xbox Live tarafından desteklenmiyor. Bu hesapla Minecraft girişi çalışmaz."),
        ),
        XERR_ADULT_VERIFICATION | XERR_ADULT_VERIFICATION_2 => m(
            tr,
            ("Adult verification needed", "Xbox needs an age check for this account (South Korea rule). Sign in at xbox.com, complete the verification, then try again."),
            ("Yetişkin doğrulaması gerekli", "Xbox bu hesap için yaş doğrulaması istiyor (Güney Kore kuralı). xbox.com'a giriş yapıp doğrulamayı tamamla, sonra tekrar dene."),
        ),
        XERR_CHILD => m(
            tr,
            (
                "This account is under 18 and must be in a Microsoft family",
                "Xbox lets under-18 accounts sign in only after an adult adds them to a Microsoft family. What to do:\n1. A parent signs in at account.microsoft.com/family with their own Microsoft account.\n2. They choose \"Add a family member\", pick \"Member\" and enter this account's email.\n3. Open the invitation email on this account and accept it.\n4. Come back and press Try again.\nStill blocked? The parent opens this account's Xbox privacy settings on the family page and allows online play and joining multiplayer games.",
            ),
            (
                "Bu hesap 18 yaş altı ve bir Microsoft ailesinde olmalı",
                "Xbox, 18 yaş altı hesapların girişine ancak bir yetişkin onları bir Microsoft ailesine eklediğinde izin veriyor. Yapılacaklar:\n1. Annen ya da baban kendi Microsoft hesabıyla account.microsoft.com/family adresine giriş yapsın.\n2. \"Aile üyesi ekle\"yi seçip \"Üye\" olarak bu hesabın e-postasını girsin.\n3. Bu hesabın e-postasına gelen daveti açıp kabul et.\n4. Geri gel ve Tekrar dene'ye bas.\nHâlâ olmuyorsa ebeveyn aile sayfasından bu hesabın Xbox gizlilik ayarlarında çevrimiçi oynamaya ve çok oyunculu oyunlara katılmaya izin versin.",
            ),
        ),
        XERR_TERMS => m(
            tr,
            ("Xbox terms not accepted", "Sign in once at xbox.com and accept the Xbox terms, then try again."),
            ("Xbox koşulları kabul edilmemiş", "Bir kez xbox.com'a giriş yapıp Xbox koşullarını kabul et, sonra tekrar dene."),
        ),
        XERR_GUARDIAN => m(
            tr,
            ("Blocked by family settings", "A parent's settings do not allow this account to play online. The parent can change it at account.microsoft.com/family (Xbox privacy settings)."),
            ("Aile ayarları engelliyor", "Ebeveyn ayarları bu hesabın çevrimiçi oynamasına izin vermiyor. Ebeveyn account.microsoft.com/family adresinden (Xbox gizlilik ayarları) değiştirebilir."),
        ),
        XERR_BANNED => m(
            tr,
            ("Xbox account suspended", "Xbox Live has suspended this account. Check the account's enforcement status at xbox.com."),
            ("Xbox hesabı askıya alınmış", "Xbox Live bu hesabı askıya almış. Durumu xbox.com'dan kontrol et."),
        ),
        other => {
            let mut u = m(tr, ("Xbox Live refused the account", "Sign in at xbox.com to see what the account needs."), ("Xbox Live hesabı reddetti", "Hesabın neye ihtiyacı olduğunu görmek için xbox.com'a giriş yap."));
            u.body = format!("{} (XErr {other})", u.body);
            u
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn child_account_message_says_what_to_do() {
        let en = MsaError::XErr(XERR_CHILD).user_message(false);
        assert!(en.title.contains("under 18"));
        assert!(en.body.contains("account.microsoft.com/family"));
        assert!(en.body.contains("Add a family member"));
        let tr = MsaError::XErr(XERR_CHILD).user_message(true);
        assert!(tr.body.contains("Aile üyesi ekle"));
    }

    #[test]
    fn every_xerr_has_its_own_text() {
        let codes = [XERR_NO_XBOX_ACCOUNT, XERR_REGION, XERR_ADULT_VERIFICATION, XERR_ADULT_VERIFICATION_2, XERR_CHILD, XERR_TERMS, XERR_GUARDIAN, XERR_BANNED];
        let generic = MsaError::XErr(1).user_message(false).title;
        for c in codes {
            assert_ne!(MsaError::XErr(c).user_message(false).title, generic, "{c}");
        }
        assert!(MsaError::XErr(42).user_message(false).body.contains("XErr 42"));
        assert!(MsaError::AppNotApproved.user_message(false).title.contains("Mojang's approval"));
        assert!(MsaError::AppNotApproved.user_message(false).body.contains("Mojang has not approved Vesper"));
    }
}
