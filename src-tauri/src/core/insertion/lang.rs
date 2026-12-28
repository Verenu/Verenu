//! Closed-class words per language, and which language a stretch of text is in.
//!
//! Lists are the right tool here: articles, pronouns, prepositions and conjunctions are finite sets that never
//! gain members, and they are exactly the words that (a) identify a language in a handful of tokens, (b) are never
//! names, and (c) cannot end a sentence. Open classes (nouns, verbs, names) are never listed by hand.

pub struct Lang {
    pub code: &'static str,
    /// Function words, never names. Also used to recognise the language.
    pub closed: &'static str,
    /// Prepositions after which a capitalised word is normally a place or a person.
    pub prep: &'static str,
    /// Days, months and similar words that this language writes in lowercase.
    pub calendar: &'static str,
}
/// Words never contain spaces, so a padded substring test is an exact word test without tables or start-up work.
pub fn has(list: &str, w: &str) -> bool {
    if w.is_empty() || w.len() > 24 {
        return false;
    }
    let (l, n) = (list.as_bytes(), w.as_bytes());
    let mut at = 0;
    while let Some(i) = list.get(at..).and_then(|s| s.find(w)) {
        let (s, e) = (at + i, at + i + n.len());
        if (s == 0 || l[s - 1] == b' ') && (e == l.len() || l[e] == b' ') {
            return true;
        }
        at = e;
        while !list.is_char_boundary(at) {
            at += 1;
        }
    }
    false
}

pub static EN: Lang = Lang { code: "en",
    closed: "the a an and or but if because although though while unless whereas that this these those is are was were be been being am i you he she it we they me him her us them my your his our their its in on at to of for with from by about into onto over after before under between through during without within until since against not no don't do does did have has had will would can could should may might must what who whom whose which when where why how there here so then than as very also too just all any some every each both either neither more most up out off yes nor such per via",
    prep: "in on at to for with from by of near about since until around during before after via against behind beside like than into through over without within onto toward towards",
    calendar: "" };

pub static OTHERS: &[Lang] = &[
    Lang { code: "de", closed: "der die das den dem des ein eine einen einem einer eines ich du er es wir mich dich uns euch mir dir ihn ihm sich mein meine meinen dein deine deinen sein seine unser unsere kein keine keinen und oder aber denn sondern dass weil wenn ob als wie was wer wo wann warum welche welcher in im ins an am auf aus bei beim mit nach von vom vor zu zum zur für gegen ohne um durch über unter zwischen seit bis ist sind war waren hat habe haben hatte wird werden wurde kann können muss müssen soll sollte will möchte darf nicht auch nur noch schon sehr so dann da hier dort heute gestern jetzt immer nie wieder vielleicht leider bald etwas nichts alle viele sagte fragte rief meinte antwortete dachte",
        prep: "in nach bei mit von für ohne aus an", calendar: "" },
    Lang { code: "fr", closed: "le la les l un une des du de d au aux je j tu il elle on nous vous ils elles me m te t se s ce c cet cette ces mon ma mes ton ta tes son sa ses notre nos votre vos leur leurs et ou mais donc car ni que qu qui quoi dont où si quand comme comment pourquoi parce puisque lorsque à en dans par pour sur sous avec sans chez vers entre avant après depuis pendant est sont était ai as a ont avait sera ne n pas plus moins très aussi encore déjà toujours jamais aujourd hier demain ici là alors puis ensuite y être avoir",
        prep: "à en au aux dans chez avec pour par vers sur sans", calendar: "lundi mardi mercredi jeudi vendredi samedi dimanche janvier février mars avril mai juin juillet août septembre octobre novembre décembre français anglais espagnol allemand italien" },
    Lang { code: "es", closed: "voy vas va vamos van fui quiero quieres quiere tengo tienes tiene necesito puedo puedes puede estoy estás empiezo hemos has han habéis he había todo todos toda todas el la los las un una unos unas lo al del de yo tú él ella nosotros ellos ellas usted ustedes me te se nos le les mi mis tu tus su sus nuestro nuestra este esta esto estos estas ese esa eso aquel y e o u pero sino que porque si cuando como cómo qué quién dónde cuándo donde quien cual a en con sin por para sobre entre hasta desde hacia según durante es son está están era fue ser estar ha han he hay no sí también muy más menos ya todavía aún siempre nunca hoy ayer mañana aquí allí ahora luego después antes entonces",
        prep: "a en con para por sin hacia desde hasta según", calendar: "lunes martes miércoles jueves viernes sábado domingo enero febrero marzo abril mayo junio julio agosto septiembre octubre noviembre diciembre español inglés francés alemán italiano" },
    Lang { code: "it", closed: "vado vai va andiamo voglio vuoi devo devi posso puoi sto tutto tutti il lo la i gli le un uno una l d del dello della dei degli delle al allo alla ai agli alle dal dalla nel nella nei nelle sul sulla di a da in con su per tra fra io tu lui lei noi voi loro mi ti si ci vi ne e ed o ma però che chi cosa se quando come dove perché quindi anche non più meno molto già ancora sempre mai è sono era sia ho hai ha abbiamo hanno mio mia tuo tua suo sua nostro questo questa quello quella oggi ieri domani qui lì ora poi dopo prima",
        prep: "a ad in con per tra su", calendar: "lunedì martedì mercoledì giovedì venerdì sabato domenica gennaio febbraio marzo aprile maggio giugno luglio agosto settembre ottobre novembre dicembre italiano inglese francese tedesco spagnolo" },
    Lang { code: "pt", closed: "vou vai vamos quero preciso posso estou estás está estamos estão tenho todo todos tudo o a os as um uma uns umas do da dos das no na nos nas ao à aos às pelo pela de em com sem por para sobre entre até desde eu tu ele ela nós eles elas você vocês me te se lhe meu minha teu seu sua nosso nossa este esta isto esse essa isso aquele e ou mas porém que porque se quando como onde quem qual é são era foi ser está estão estar tem têm há não sim também muito mais menos já ainda sempre nunca hoje ontem amanhã aqui ali agora depois antes então gente",
        prep: "a em com para por até", calendar: "segunda terça quarta quinta sexta sábado domingo janeiro fevereiro março abril maio junho julho agosto setembro outubro novembro dezembro português inglês francês espanhol" },
    Lang { code: "ca", closed: "el la els les l un una uns unes del dels al als de d a en amb per sense sobre entre jo tu ell ella nosaltres vosaltres em et es ens us i o però que si quan com on qui què perquè és són era ser està hi ha no sí també molt més ja encara sempre mai avui demà ahir aquí ara després abans",
        prep: "a en amb per", calendar: "dilluns dimarts dimecres dijous divendres dissabte diumenge gener febrer març abril maig juny juliol agost setembre octubre novembre desembre català anglès" },
    Lang { code: "nl", closed: "de het een ik jij je hij zij ze wij we jullie u mij me hem haar ons hun mijn jouw zijn onze dit dat deze die en of maar want dus omdat als dan toen wanneer waar wie wat hoe waarom in op aan van voor met naar bij uit over onder tussen tot na door zonder tegen is was waren ben bent heb hebt heeft had hebben wordt worden kan kunnen moet moeten zal zou wil niet geen ook nog al heel erg nu hier daar er vandaag morgen gisteren altijd nooit weer misschien te om",
        prep: "in naar met voor van bij uit door", calendar: "maandag dinsdag woensdag donderdag vrijdag zaterdag zondag januari februari maart april mei juni juli augustus september oktober november december ochtends middags avonds" },
    Lang { code: "sv", closed: "och att det den de en ett jag du han hon vi ni dom mig dig sig oss er min mitt din ditt sin hans hennes vår som om men eller när var vad vem hur varför i på av för med till från hos vid under över efter före mellan utan är vara har hade blir blev kan ska skulle vill måste inte också bara mycket mer här där nu då idag imorgon igår alltid aldrig igen kanske så",
        prep: "i på till från med av för hos", calendar: "måndag tisdag onsdag torsdag fredag lördag söndag januari februari mars april maj juni juli augusti september oktober november december svenska engelska" },
    Lang { code: "da", closed: "og at det den de en et jeg du han hun vi dem mig dig sig os min mit din dit sin hans hendes vores som om men eller når hvor hvad hvem hvordan hvorfor i på af for med til fra hos ved under over efter før mellem uden er var være har havde bliver blev kan skal skulle vil må ikke også bare meget mere her der nu da ikke alltid aldrig igen kanskje måske så",
        prep: "i på til fra med af av for hos", calendar: "mandag tirsdag onsdag torsdag fredag lørdag søndag januar februar marts mars april maj mai juni juli august september oktober november december desember dansk norsk engelsk" },
    Lang { code: "pl", closed: "chcę chcesz mogę muszę idę i a ale lub albo że żeby bo więc jeśli jeżeli gdy kiedy jak co kto gdzie dlaczego czy w we z ze na do od po za przed nad pod przez dla bez o u przy między ja ty on ona ono my wy oni one mnie ciebie jego jej nas was ich mi ci mu się mój moja moje twój nasz to ten ta te tam tu tutaj jest są był była było być ma mam mają nie tak też także bardzo już jeszcze zawsze nigdy dziś dzisiaj jutro wczoraj teraz potem",
        prep: "w we z ze do od na dla u przez", calendar: "poniedziałek wtorek środa środę czwartek piątek sobota sobotę niedziela niedzielę styczeń stycznia styczniu luty lutego lutym marzec marca marcu kwiecień kwietnia kwietniu maj maja maju czerwiec czerwca czerwcu lipiec lipca lipcu sierpień sierpnia sierpniu wrzesień września wrześniu październik października październiku listopad listopada listopadzie grudzień grudnia grudniu" },
    Lang { code: "cs", closed: "chci chceš můžu musím jdu a i ale nebo že aby protože když pokud jak co kdo kde proč v ve z ze na do od po za před nad pod přes pro bez o u při mezi já ty on ona ono my vy oni mě tě ho ji nás vás jim mi ti mu se si můj moje tvůj náš to ten ta tam tady je jsou byl byla bylo být má mám není ne ano také taky velmi už ještě vždy nikdy dnes zítra včera teď pak",
        prep: "v ve z ze do od na pro u", calendar: "pondělí úterý středa středu čtvrtek pátek sobota sobotu neděle neděli leden ledna lednu únor února únoru březen března březnu duben dubna dubnu květen května květnu červen června červnu červenec července červenci srpen srpna srpnu září říjen října říjnu listopad listopadu prosinec prosince prosinci" },
    Lang { code: "tr", closed: "ve veya ama fakat çünkü ki eğer bir bu şu o ben sen biz siz onlar bana sana ona bize beni seni onu de da ile için gibi kadar göre sonra önce değil var yok mı mi mu mü ne nasıl neden nerede kim çok daha en hiç her bugün yarın dün şimdi burada orada evet hayır belki olarak tamam bence iyi",
        prep: "", calendar: "pazartesi salı çarşamba perşembe cuma cumartesi pazar ocak şubat mart nisan mayıs haziran temmuz ağustos eylül ekim kasım aralık" },
    Lang { code: "vi", closed: "tôi bạn anh chị em nó chúng ta họ là và hoặc nhưng vì nếu khi thì mà của cho với trong ngoài trên dưới ở tại từ đến này đó đây kia không có được bị đã đang sẽ rất cũng chỉ còn hôm nay mai gì ai sao nào những các một cái con",
        prep: "ở tại đến từ với của cho", calendar: "" },
    Lang { code: "id", closed: "saya aku kamu anda dia kami kita mereka ini itu yang dan atau tetapi tapi karena jika kalau saat ketika bahwa di ke dari pada untuk dengan tanpa oleh dalam adalah ada tidak bukan sudah belum akan sedang bisa harus sangat juga hanya lagi sekarang besok kemarin hari apa siapa mana bagaimana mengapa",
        prep: "di ke dari dengan untuk oleh hari bulan", calendar: "" },
    Lang { code: "ru", closed: "хочу хочешь могу иду и а но или что чтобы потому если когда как где куда кто почему в во на с со к ко от до из у о об по за под над при про для без через между я ты он она оно мы вы они меня тебя его её нас их мне тебе ему ей нам им мой моя моё мои твой наш это этот эта эти тот та там тут здесь есть был была было были быть не да нет тоже также очень уже ещё всегда никогда сегодня завтра вчера сейчас теперь потом только",
        prep: "в во на с со к из от до у для без", calendar: "понедельник вторник среда среду четверг пятница пятницу суббота субботу воскресенье январь января январе февраль февраля феврале март марта марте апрель апреля апреле май мая мае июнь июня июне июль июля июле август августа августе сентябрь сентября сентябре октябрь октября октябре ноябрь ноября ноябре декабрь декабря декабре" },
    Lang { code: "uk", closed: "і й та але або що щоб бо якщо коли як де хто чому в у на з із зі до від по за під над при про для без через між я ти він вона воно ми ви вони мене тебе його її нас вас їх мені тобі йому нам вам мій моя твій наш це цей ця ці той там тут є був була було були бути не так ні теж також дуже вже ще завжди ніколи сьогодні завтра вчора зараз потім",
        prep: "в у на з із зі до від для без", calendar: "понеділок вівторок середа середу четвер п'ятниця п'ятницю субота суботу неділя неділю січень січня січні лютий лютого лютому березень березня березні квітень квітня квітні травень травня травні червень червня червні липень липня липні серпень серпня серпні вересень вересня вересні жовтень жовтня жовтні листопад листопада листопаді грудень грудня грудні" },
    Lang { code: "el", closed: "θέλω θέλεις μπορώ πάω ο η το οι τα του της των τον την τη στο στη στην στον στα στους σε με για από ως προς χωρίς και κι ή αλλά όμως ότι πως που αν όταν γιατί επειδή να θα δεν μην εγώ εσύ αυτός αυτή αυτό εμείς εσείς μου σου μας σας τους είναι ήταν έχω έχεις έχει έχουμε τι ποιος πού πώς πότε πολύ πιο ήδη ακόμα πάντα ποτέ σήμερα αύριο χθες εδώ εκεί τώρα μετά",
        prep: "σε στο στη στην στον από για με στα", calendar: "" },
];
/// A language we do not know: no closed words, no exceptions.
pub static UNKNOWN: Lang = Lang {
    code: "",
    closed: "",
    prep: "",
    calendar: "",
};

/// The words that end a phrase that is still waiting for its other half ("the", "and", "we", "because").
pub fn dangles(l: &Lang, w: &str) -> bool {
    has(l.closed, w) && !has("this that these those there here so too very also not no yes more most all any some out up off him them us it me both neither either each before after since", w)
}

pub fn words(t: &str) -> impl Iterator<Item = &str> {
    t.split(|c: char| !(c.is_alphanumeric() || c == '\u{301}' || c == '\u{306}' || c == '\u{308}'))
        .filter(|w| !w.is_empty())
}

/// Word -> one bit per language that lists it (bit 0 = English, bit n = OTHERS[n-1]). About 2500 entries, filled once.
static INDEX: std::sync::LazyLock<std::collections::HashMap<&'static str, u32>> =
    std::sync::LazyLock::new(|| {
        let mut m = std::collections::HashMap::with_capacity(4096);
        for (n, l) in std::iter::once(&EN).chain(OTHERS).enumerate() {
            for w in l.closed.split(' ').chain(l.calendar.split(' ')) {
                *m.entry(w).or_insert(0) |= 1 << n;
            }
        }
        m
    });

/// The "d" of "I'd" and the "s" of "let's" are no words, although "d'" and "s'" are French ones.
fn contracted(text: &str, w: &str) -> bool {
    let before = &text[..w.as_ptr() as usize - text.as_ptr() as usize];
    w.len() <= 2
        && has("s t d m re ll ve", w)
        && before
            .strip_suffix(['\'', '’'])
            .is_some_and(|b| b.ends_with(char::is_alphanumeric))
}

/// The language of the text around the caret. `texts` are short: a tail of the field and a head of the payload.
/// The dictation setting only breaks ties, because people dictate in more than one language.
pub fn detect(setting: &str, texts: [&str; 2], english: impl Fn(&str) -> bool) -> &'static Lang {
    let setting = if setting == "no" || setting == "nb" {
        "da"
    } else {
        setting
    };
    let cased: Vec<&str> = texts
        .iter()
        .flat_map(|t| words(t).filter(|w| !contracted(t, w)))
        .collect();
    let low: Vec<String> = cased
        .iter()
        .map(|w| super::words::lower_simple(w))
        .collect();
    let mut hits = [0usize; 32];
    // The first word of either text is a capital because it comes first, which says nothing about its language. That
    // only counts when some other word is not English.
    let second = words(texts[0]).filter(|w| !contracted(texts[0], w)).count();
    let strange = low
        .iter()
        .zip(&cased)
        .any(|(w, c)| w.len() > 3 && c.starts_with(char::is_lowercase) && !english(w));
    for (at, (w, cased)) in low.iter().zip(&cased).enumerate() {
        let bits = INDEX.get(w.as_str()).copied().unwrap_or(0);
        // "Ask Ben and Dan", "Blood type O", "I said": a capital makes a foreign small word half as likely.
        let doubtful = !(strange && (at == 0 || at == second))
            && cased.starts_with(char::is_uppercase)
            && (w.chars().count() == 1 || english(w));
        for (n, h) in hits.iter_mut().enumerate() {
            let weight = match n {
                0 => 2,
                // Only English has a word that is always a capital "I".
                _ if *cased == "I" => 0,
                _ if doubtful => 1,
                _ => 2,
            };
            *h += weight * (bits >> n & 1) as usize;
        }
    }
    // "Urgent" + "!" could be either, so the setting decides.
    if hits[0] == 0 && low.len() <= 2 && setting != "en" {
        if let Some(l) = OTHERS.iter().find(|l| l.code == setting) {
            return l;
        }
    }
    // English wins ties, the configured language wins them first.
    let mut best = (&EN, 2 * hits[0] + 1);
    for (n, l) in OTHERS.iter().enumerate() {
        let s = 2 * hits[n + 1] + 2 * (l.code == setting && hits[n + 1] > 0) as usize;
        if s > best.1 {
            best = (l, s);
        }
    }
    // Letters are used as labels in every language: "Vitamin" + "C helps."
    let low: Vec<&String> = low.iter().filter(|w| w.len() > 1).collect();
    let known = low.iter().filter(|w| w.is_ascii() && english(w)).count();
    // "Mom, I said hi" is not Catalan, although "i" and "hi" are Catalan words.
    let foreign = OTHERS
        .iter()
        .position(|l| l.code == best.0.code)
        .map_or(0, |n| hits[n + 1]);
    let all_english = known == low.len() && (hits[0] > 0 || foreign < 2) && best.0.code != setting;
    if best.0.code != "en" && !all_english {
        return best.0;
    }
    if all_english {
        return &EN;
    }
    // "Urgent" + "!" could be either, so the setting decides.
    if hits[0] == 0 && setting != "en" {
        if let Some(l) = OTHERS.iter().find(|l| l.code == setting) {
            return l;
        }
    }
    if best.1 > 1 || 2 * known >= low.len() {
        return &EN;
    }
    OTHERS
        .iter()
        .find(|l| l.code == setting)
        .unwrap_or(&UNKNOWN)
}
