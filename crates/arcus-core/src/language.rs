//! The interface's language. The texts are written in English in the code, and `t` gives the one to show.

use std::sync::atomic::{AtomicBool, Ordering};

use chrono::{Datelike, NaiveDate};
use serde::Deserialize;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(from = "String")]
pub enum Language {
    /// The system's, or English when Arcus doesn't speak it.
    #[default]
    System,
    English,
    French,
}

impl From<String> for Language {
    fn from(name: String) -> Self {
        match name.as_str() {
            "en" => Self::English,
            "fr" => Self::French,
            _ => Self::System,
        }
    }
}

impl Language {
    pub fn key(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::English => "en",
            Self::French => "fr",
        }
    }

    /// The language as Chromium and websites are told it: "fr-FR". `system` is a locale such as "fr_FR.UTF-8".
    pub fn tag(self, system: &str) -> String {
        let system = tag_of(system);
        match self {
            Self::System => system,
            // A French speaker in Canada keeps their own French.
            Self::French if system == "fr" || system.starts_with("fr-") => system,
            Self::French => "fr-FR".to_owned(),
            Self::English if system == "en" || system.starts_with("en-") => system,
            Self::English => "en-US".to_owned(),
        }
    }
}

fn tag_of(locale: &str) -> String {
    let name = locale.split(['.', '@']).next().unwrap_or_default().trim();
    match name {
        "" | "C" | "POSIX" => "en-US".to_owned(),
        name => name.replace('_', "-"),
    }
}

/// The locale programs should speak, by the usual variables.
#[cfg(not(windows))]
pub fn system_locale() -> String {
    ["LC_ALL", "LC_MESSAGES", "LANG"].into_iter().find_map(|name| std::env::var(name).ok().filter(|value| !value.is_empty())).unwrap_or_default()
}

/// The language Windows itself is shown in, such as "fr-FR".
#[cfg(windows)]
pub fn system_locale() -> String {
    use windows_sys::Win32::Globalization::{GetUserDefaultUILanguage, LCIDToLocaleName};

    // LOCALE_NAME_MAX_LENGTH, the zero at the end included.
    let mut name = [0u16; 85];
    // SAFETY: the buffer is as long as it is said to be, and only written to during the call.
    let length = unsafe { LCIDToLocaleName(GetUserDefaultUILanguage().into(), name.as_mut_ptr(), name.len() as i32, 0) };
    // The length counts the zero. None at all is a failure.
    String::from_utf16_lossy(&name[..(length.max(1) - 1) as usize])
}

/// What websites are asked for, best first. English comes last: more sites have it than any other.
pub fn accepted(tag: &str) -> String {
    let mut list = vec![tag];
    let base = tag.split('-').next().unwrap_or(tag);
    for next in [base, "en-US", "en"] {
        // Someone who reads British English isn't asking for the American one.
        if !list.contains(&next) && !(next == "en-US" && base == "en") {
            list.push(next);
        }
    }
    list.join(",")
}

static FRENCH: AtomicBool = AtomicBool::new(false);

/// Every `t` from now on is in this language.
pub fn speak(tag: &str) {
    FRENCH.store(tag == "fr" || tag.starts_with("fr-"), Ordering::Relaxed);
}

pub fn speaks_french() -> bool {
    FRENCH.load(Ordering::Relaxed)
}

/// The text in the interface's language. One without a translation stays in English.
pub fn t(text: &'static str) -> &'static str {
    if FRENCH.load(Ordering::Relaxed) { french(text).unwrap_or(text) } else { text }
}

/// `t` for a text with a gap in it, written `{}`.
pub fn t_with(text: &'static str, value: &str) -> String {
    t(text).replacen("{}", value, 1)
}

/// A file's size as people read it: "12.3 MB", or "12,3 Mo".
pub fn size(bytes: u64) -> String {
    let french = FRENCH.load(Ordering::Relaxed);
    let units = if french { ["o", "Ko", "Mo", "Go", "To"] } else { ["B", "KB", "MB", "GB", "TB"] };
    let (mut value, mut unit) = (bytes as f64, 0);
    while value >= 1000. && unit + 1 < units.len() {
        value /= 1000.;
        unit += 1;
    }
    let number = if unit == 0 || value >= 100. { format!("{value:.0}") } else { format!("{value:.1}") };
    format!("{} {}", if french { number.replace('.', ",") } else { number }, units[unit])
}

/// "Today", "Yesterday", or "Monday, December 21, 2026".
pub fn day(day: NaiveDate, today: NaiveDate) -> String {
    if day == today {
        return t("Today").to_owned();
    }
    if Some(day) == today.pred_opt() {
        return t("Yesterday").to_owned();
    }
    let (weekday, month) = (day.weekday().num_days_from_monday() as usize, day.month0() as usize);
    if FRENCH.load(Ordering::Relaxed) {
        const DAYS: [&str; 7] = ["Lundi", "Mardi", "Mercredi", "Jeudi", "Vendredi", "Samedi", "Dimanche"];
        const MONTHS: [&str; 12] =
            ["janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre"];
        let first = if day.day() == 1 { "er" } else { "" };
        return format!("{} {}{first} {} {}", DAYS[weekday], day.day(), MONTHS[month], day.year());
    }
    day.format("%A, %B %-d, %Y").to_string()
}

fn french(text: &str) -> Option<&'static str> {
    Some(match text {
        // Commands
        "New Tab" => "Nouvel onglet",
        "New Private Window" => "Nouvelle fenêtre privée",
        "Open Command Bar" => "Ouvrir la barre de commandes",
        "Close Tab" => "Fermer l'onglet",
        "Restore Last Closed Tab" => "Rouvrir le dernier onglet fermé",
        "Copy URL" => "Copier l'URL",
        "Find in Page" => "Rechercher dans la page",
        "Find Next" => "Résultat suivant",
        "Find Previous" => "Résultat précédent",
        "Show or Hide Sidebar" => "Afficher ou masquer la barre latérale",
        "Show Sidebar Only on Hover" => "Afficher la barre latérale au survol",
        "Refresh the Page" => "Actualiser la page",
        "Force Refresh the Page" => "Actualiser la page sans le cache",
        "Stop Loading" => "Arrêter le chargement",
        "Go Back" => "Page précédente",
        "Go Forward" => "Page suivante",
        "Zoom In" => "Zoom avant",
        "Zoom Out" => "Zoom arrière",
        "Zoom to Actual Size" => "Taille réelle",
        "Developer Tools" => "Outils de développement",
        "Full Screen" => "Plein écran",
        "Pin/Unpin Tab" => "Épingler ou détacher l'onglet",
        "Add to Favorites" => "Ajouter aux favoris",
        "Rename Tab" => "Renommer l'onglet",
        "Duplicate Tab" => "Dupliquer l'onglet",
        "Reset Pinned Tab" => "Réinitialiser l'onglet épinglé",
        "Mute/Unmute Tab" => "Couper ou remettre le son de l'onglet",
        "Next Tab" => "Onglet suivant",
        "Previous Tab" => "Onglet précédent",
        "Last Used Tab" => "Dernier onglet utilisé",
        "Clear Today" => "Vider Aujourd'hui",
        "New Folder" => "Nouveau dossier",
        "New Space" => "Nouvel espace",
        "Rename Space" => "Renommer l'espace",
        "Next Space Theme" => "Thème d'espace suivant",
        "Delete Space" => "Supprimer l'espace",
        "Next Space" => "Espace suivant",
        "Previous Space" => "Espace précédent",
        "Use GNOME Keyring" => "Utiliser GNOME Keyring",
        "History" => "Historique",
        "Downloads" => "Téléchargements",
        "Settings" => "Réglages",
        "Quit" => "Quitter",

        // The command bar
        "Search or Enter URL…" => "Rechercher ou saisir une URL…",
        "Name" => "Nom",
        "New folder's name" => "Nom du nouveau dossier",
        "New space's name" => "Nom du nouvel espace",
        "Space's name" => "Nom de l'espace",
        "Open address" => "Ouvrir l'adresse",
        "Search {}" => "Rechercher avec {}",
        "Past search" => "Recherche passée",
        "Command" => "Commande",
        "Switch to tab" => "Aller à l'onglet",

        // The find bar
        "Find in page" => "Rechercher dans la page",
        "No match" => "Aucun résultat",
        "1 match" => "1 résultat",
        "{} matches" => "{} résultats",
        "Close" => "Fermer",

        // The sidebar and its menus
        "Hide Sidebar" => "Masquer la barre latérale",
        "Keep Sidebar Open" => "Garder la barre latérale ouverte",
        "Minimize" => "Réduire",
        "Maximize" => "Agrandir",
        "Clear" => "Vider",
        "Archive the tabs you aren't using" => "Archiver les onglets non utilisés",
        "Ctrl+T opens a tab" => "Ctrl+T ouvre un onglet",
        "Private Browsing" => "Navigation privée",
        "New Private Tab" => "Nouvel onglet privé",
        "Private Tabs" => "Onglets privés",
        "Back to Normal Tabs" => "Revenir aux onglets normaux",
        "Close Private Tabs" => "Fermer les onglets privés",
        "Private tabs need a newer Android System WebView. The Play Store has it." => {
            "Les onglets privés demandent un Android System WebView plus récent, disponible sur le Play Store."
        }
        "Arcus keeps no history or tabs from here. Cookies are erased when you close the private tabs." => {
            "Arcus ne garde ni historique ni onglets d'ici. Les cookies sont effacés quand vous fermez les onglets privés."
        }
        "Arcus keeps no history, tabs or cookies from this window. They go when you close it." => {
            "Arcus ne garde ni historique, ni onglets, ni cookies de cette fenêtre. Tout part quand vous la fermez."
        }
        "Your downloads stay. Websites and your network can still see what you do." => {
            "Vos téléchargements restent. Les sites et votre réseau peuvent toujours voir ce que vous faites."
        }
        "Rename…" => "Renommer…",
        "Delete Folder" => "Supprimer le dossier",
        "Unpin Tab" => "Détacher l'onglet",
        "Pin Tab" => "Épingler l'onglet",
        "Remove from Favorites" => "Retirer des favoris",
        "Move to {}" => "Déplacer vers {}",
        "Unmute Tab" => "Remettre le son",
        "Mute Tab" => "Couper le son",
        "Open Link in New Tab" => "Ouvrir le lien dans un nouvel onglet",
        "Copy Link" => "Copier le lien",
        "Copy Image" => "Copier l'image",
        "Save Image" => "Enregistrer l'image",
        "Copy Image Address" => "Copier l'adresse de l'image",
        "Cut" => "Couper",
        "Copy" => "Copier",
        "Paste" => "Coller",

        // The history
        "Search your history" => "Rechercher dans l'historique",
        "The pages you visit will be here" => "Les pages visitées seront ici",
        "No page matches" => "Aucune page ne correspond",
        "Remove from History" => "Retirer de l'historique",
        "Today" => "Aujourd'hui",
        "Yesterday" => "Hier",

        // The downloads
        "No downloads yet" => "Aucun téléchargement pour l'instant",
        "Open Folder" => "Ouvrir le dossier",
        "Show in Folder" => "Afficher dans le dossier",
        "Pause" => "Mettre en pause",
        "Resume" => "Reprendre",
        "Try Again" => "Réessayer",
        "Remove from List" => "Retirer de la liste",
        "Paused" => "En pause",
        "Canceled" => "Annulé",
        "Didn't finish" => "Interrompu",
        "Moved or deleted" => "Déplacé ou supprimé",

        // Messages
        "Your tabs couldn't be saved. Is the disk full?" => "Impossible d'enregistrer vos onglets. Le disque est-il plein ?",
        "Downloading {}" => "Téléchargement de {}",
        "{} is in your downloads" => "{} est dans vos téléchargements",
        "{} didn't download" => "Échec du téléchargement de {}",
        "The page didn't load ({})" => "La page n'a pas pu se charger ({})",
        "The page crashed. Refresh to load it again." => "La page a planté. Actualisez pour la recharger.",
        "No tab is open. Ctrl+Q quits." => "Aucun onglet ouvert. Ctrl+Q pour quitter.",
        "No closed tab to restore" => "Aucun onglet fermé à rouvrir",
        "Copied the URL" => "URL copiée",
        "Copied the link" => "Lien copié",
        "Copied the image" => "Image copiée",
        "The image couldn't be copied" => "Impossible de copier l'image",
        "The sidebar comes out at the left edge" => "La barre latérale apparaît au bord gauche",
        "Sidebar hidden. Ctrl+S: show, Ctrl+Shift+S: on hover" => "Barre masquée. Ctrl+S : afficher, Ctrl+Maj+S : au survol",
        "This is your only space" => "C'est votre seul espace",
        "The private window couldn't open" => "Impossible d'ouvrir la fenêtre privée",
        "Extensions are managed in a normal window" => "Les extensions se gèrent dans une fenêtre normale",
        "Restart Arcus for the change to apply" => "Redémarrez Arcus pour appliquer le changement",

        "This page" => "Cette page",
        "The file" => "Le fichier",
        "Split View" => "Vue partagée",
        "Untitled" => "Sans titre",

        // Questions
        "Cancel" => "Annuler",
        "Open" => "Ouvrir",
        "Delete" => "Supprimer",
        "Open this {} link in another app?" => "Ouvrir ce lien {} dans une autre application ?",

        // On a phone
        "Share" => "Partager",
        "Not secure" => "Non sécurisé",
        "No app opens this link" => "Aucune application n'ouvre ce lien",
        "This file can't be downloaded here yet" => "Ce fichier ne peut pas encore être téléchargé ici",
        "The connection to {} isn't secure. The page was stopped." => "La connexion à {} n'est pas sécurisée. La page a été arrêtée.",
        "Delete {}?" => "Supprimer {} ?",
        "Its tabs go to the archive. Its folders are removed." => "Ses onglets vont dans l'archive. Ses dossiers sont supprimés.",
        "1 page, kept on this phone." => "1 page, gardée sur ce téléphone.",
        "{} pages, kept on this phone." => "{} pages, gardées sur ce téléphone.",
        "The search will no longer suggest the pages you visited. Open tabs stay." => {
            "La recherche ne proposera plus les pages visitées. Les onglets ouverts restent."
        }
        "Stop asking for GNOME Keyring?" => "Ne plus demander GNOME Keyring ?",
        "Chromium will choose where its key goes, from the next start. If it chooses another place, sites will ask you to sign in again." => {
            "Chromium choisira où ranger sa clé, dès le prochain démarrage. S'il choisit un autre endroit, les sites vous demanderont de vous reconnecter."
        }
        "Stop Asking" => "Ne plus demander",
        "Use GNOME Keyring?" => "Utiliser GNOME Keyring ?",
        "It keeps the key that encrypts your cookies, from the next start. If the keyring is locked, it will ask for its password when Arcus starts." => {
            "Il garde la clé qui chiffre vos cookies, dès le prochain démarrage. S'il est verrouillé, il demandera son mot de passe au lancement d'Arcus."
        }
        "Use Keyring" => "Utiliser",
        "{} wants to {what}" => "{} veut {what}",
        "Allow" => "Autoriser",
        "Don't Allow" => "Ne pas autoriser",
        "use your camera and microphone" => "utiliser votre caméra et votre micro",
        "use your camera" => "utiliser votre caméra",
        "use your microphone" => "utiliser votre micro",
        "record your screen" => "enregistrer votre écran",
        "know your location" => "connaître votre position",
        "send you notifications" => "vous envoyer des notifications",
        "read your clipboard" => "lire votre presse-papiers",
        "use your MIDI devices" => "utiliser vos appareils MIDI",
        "see how your screens are arranged" => "voir la disposition de vos écrans",
        "download several files" => "télécharger plusieurs fichiers",
        "change files on your computer" => "modifier des fichiers sur votre ordinateur",
        "reach devices on your network" => "accéder aux appareils de votre réseau",
        "reach other apps on this computer" => "accéder à d'autres applications de cet ordinateur",
        "{} says" => "Message de {}",
        "Sign in to {}" => "Se connecter à {}",
        "Sign in to the proxy {}" => "Se connecter au proxy {}",
        "The connection isn't encrypted. Others on the network could read your password." => {
            "La connexion n'est pas chiffrée. D'autres personnes sur le réseau pourraient lire votre mot de passe."
        }
        "Username" => "Identifiant",
        "Password" => "Mot de passe",
        "Sign In" => "Se connecter",
        "OK" => "OK",
        "Leave this page?" => "Quitter cette page ?",
        "What you changed on it may not be saved." => "Vos modifications risquent d'être perdues.",
        "Leave" => "Quitter",
        "Stay" => "Rester",
        "Clear your history?" => "Effacer votre historique ?",
        "The command bar will no longer suggest the pages you visited. Open tabs stay." => {
            "La barre de commandes ne proposera plus les pages visitées. Les onglets ouverts restent."
        }

        // Settings
        "General" => "Général",
        "Appearance" => "Apparence",
        "Spaces" => "Espaces",
        "Extensions" => "Extensions",
        "Privacy" => "Confidentialité",
        "Shortcuts" => "Raccourcis",
        "About" => "À propos",
        "Default browser" => "Navigateur par défaut",
        "Opens the links you click in other apps." => "Ouvre les liens cliqués dans les autres applications.",
        "Opens the links you click in other apps. Windows has you confirm it in its settings." => {
            "Ouvre les liens cliqués dans les autres applications. Windows vous le fait confirmer dans ses paramètres."
        }
        "Make Default" => "Définir par défaut",
        "Arcus is the default" => "Arcus est le navigateur par défaut",
        "Install Arcus first: it isn't in the applications menu" => "Installez d'abord Arcus : il n'est pas dans le menu des applications",
        "The default browser couldn't be changed" => "Impossible de changer le navigateur par défaut",
        "Language" => "Langue",
        "Changes at once here. Websites and Chromium's own messages follow after a restart." => {
            "S'applique tout de suite ici. Les sites et les messages de Chromium suivent après un redémarrage."
        }
        "System" => "Système",
        "Search engine" => "Moteur de recherche",
        "Used when what you type isn't an address." => "Utilisé quand le texte saisi n'est pas une adresse.",
        "New tabs" => "Nouveaux onglets",
        "Where they go in Today." => "Leur place dans Aujourd'hui.",
        "Top" => "En haut",
        "Bottom" => "En bas",
        "Open links next to their page" => "Ouvrir les liens à côté de leur page",
        "Off, they go where new tabs go." => "Sinon, ils vont avec les nouveaux onglets.",
        "Archive unused tabs" => "Archiver les onglets inutilisés",
        "Only in Today. Pinned tabs and favorites stay." => "Seulement dans Aujourd'hui. Les onglets épinglés et les favoris restent.",
        "Import bookmarks" => "Importer des favoris",
        "Into a Favorites folder, in this space's pinned tabs. For Firefox and others, export them to an HTML file first." => {
            "Dans un dossier Favoris, parmi les onglets épinglés de cet espace. Pour Firefox et les autres, exportez-les d'abord dans un fichier HTML."
        }
        "From a File…" => "Depuis un fichier…",
        "Favorites" => "Favoris",
        "No bookmarks could be read from this file" => "Impossible de lire des favoris dans ce fichier",
        "No new bookmark to import" => "Aucun nouveau favori à importer",
        "1 bookmark imported" => "1 favori importé",
        "{} bookmarks imported" => "{} favoris importés",

        // Extensions
        "Read and change what is on every website" => "Lire et modifier le contenu de tous les sites",
        "Read and change what is on {}" => "Lire et modifier le contenu de {}",
        "See the pages you visit" => "Voir les pages que vous visitez",
        "Read and change Chromium's bookmarks" => "Lire et modifier les favoris de Chromium",
        "Block parts of any page" => "Bloquer des éléments sur toutes les pages",
        "Manage downloads" => "Gérer les téléchargements",
        "Read what you copy" => "Lire ce que vous copiez",
        "Know where you are" => "Connaître votre position",
        "Talk to other programs on this computer" => "Communiquer avec d'autres programmes de cet ordinateur",
        "Manage your other extensions" => "Gérer vos autres extensions",
        "Change privacy settings" => "Modifier les réglages de confidentialité",
        "Choose where your traffic goes" => "Choisir par où passe votre connexion",
        "Control pages like the developer tools do" => "Contrôler les pages comme les outils de développement",
        "Record what is on a page" => "Enregistrer le contenu d'une page",
        "Use Chromium's permission \"{}\"" => "Utiliser l'autorisation « {} » de Chromium",
        "It asks for nothing special" => "Aucune autorisation particulière",
        "This extension couldn't be read" => "Impossible de lire cette extension",
        "The store sent another extension than this one" => "Le store a envoyé une autre extension que celle-ci",
        "This extension is too old for today's Chromium" => "Cette extension est trop ancienne pour le Chromium actuel",
        "Arcus can only add extensions, not themes or apps" => "Arcus ne peut ajouter que des extensions, pas des thèmes ni des applications",
        "This extension couldn't be saved. Is the disk full?" => "Impossible d'enregistrer cette extension. Le disque est-il plein ?",
        "The extension" => "L'extension",
        "The extension didn't download" => "L'extension n'a pas pu être téléchargée",
        "Add {}?" => "Ajouter {} ?",
        "It will be able to:" => "Elle pourra :",
        "Add" => "Ajouter",
        "Remove {}?" => "Supprimer {} ?",
        "Remove" => "Supprimer",
        "It stops at the next start of Arcus." => "Elle s'arrêtera au prochain démarrage d'Arcus.",
        "{} is ready" => "{} est prête",
        "It starts with Arcus. Restart now? Your tabs come back." => "Elle démarre avec Arcus. Redémarrer maintenant ? Vos onglets reviendront.",
        "Restart" => "Redémarrer",
        "Later" => "Plus tard",
        "Arcus couldn't restart. Quit it and open it again." => "Arcus n'a pas pu redémarrer. Quittez-le et rouvrez-le.",
        "Restart Arcus to apply" => "Redémarrez Arcus pour appliquer",
        "Manage Extensions" => "Gérer les extensions",
        "No extensions yet" => "Aucune extension pour l'instant",
        "Extensions come from the Chrome Web Store. Those that need their own window or menu may not fully work here." => {
            "Les extensions viennent du Chrome Web Store. Celles qui ont besoin de leur propre fenêtre ou menu peuvent ne pas marcher entièrement ici."
        }
        "Chrome Web Store" => "Chrome Web Store",

        // Updates
        "New update available" => "Nouvelle mise à jour disponible",
        "Arcus {} is out. You have {what}." => "Arcus {} est sorti. Vous avez la version {what}.",
        "Dismiss" => "Ignorer",
        "Downloading the update" => "Téléchargement de la mise à jour",
        "Getting the update ready" => "Préparation de la mise à jour",
        "The update is ready" => "La mise à jour est prête",
        "Arcus restarts and your tabs come back." => "Arcus redémarre et vos onglets reviennent.",
        "The update didn't work" => "La mise à jour a échoué",
        "It couldn't be downloaded. Check your connection." => "Impossible de la télécharger. Vérifiez votre connexion.",
        "The downloaded file is damaged." => "Le fichier téléchargé est endommagé.",
        "It couldn't be installed. Is the disk full?" => "Impossible de l'installer. Le disque est-il plein ?",
        "This version needs a more recent system." => "Cette version demande un système plus récent.",

        // Passwords
        "Passwords" => "Mots de passe",
        "Save the password of {} on {what}?" => "Enregistrer le mot de passe de {} sur {what} ?",
        "Save the password for {}?" => "Enregistrer le mot de passe pour {} ?",
        "Update the password of {} on {what}?" => "Mettre à jour le mot de passe de {} sur {what} ?",
        "Update the password for {}?" => "Mettre à jour le mot de passe pour {} ?",
        "Save" => "Enregistrer",
        "Update" => "Mettre à jour",
        "Not Now" => "Pas maintenant",
        "Password saved" => "Mot de passe enregistré",
        "No username" => "Sans identifiant",
        "Search your passwords" => "Rechercher un mot de passe",
        "Encrypted on this computer. The key is in your system's keyring." => "Chiffrés sur cet ordinateur. La clé est dans le trousseau du système.",
        "Import passwords" => "Importer des mots de passe",
        "In your other browser or password manager, export them to a CSV file. Then choose that file here." => {
            "Dans votre autre navigateur ou gestionnaire de mots de passe, exportez-les en fichier CSV. Choisissez ensuite ce fichier ici."
        }
        "Choose a File…" => "Choisir un fichier…",
        "No passwords could be read from this file" => "Aucun mot de passe lisible dans ce fichier",
        "Your keyring couldn't be reached. Without it, Arcus keeps no passwords." => {
            "Impossible d'accéder à votre trousseau. Sans lui, Arcus n'enregistre aucun mot de passe."
        }
        "The key of your passwords is no longer in the keyring, so they can't be read." => {
            "La clé de vos mots de passe n'est plus dans le trousseau, ils sont donc illisibles."
        }
        "The file of your passwords couldn't be read" => "Impossible de lire le fichier de vos mots de passe",
        "Your passwords couldn't be saved. Is the disk full?" => "Impossible d'enregistrer vos mots de passe. Le disque est-il plein ?",
        "Start Over…" => "Repartir de zéro…",
        "Start over without these passwords?" => "Repartir sans ces mots de passe ?",
        "The unreadable file stays in Arcus's folder, under another name." => "Le fichier illisible reste dans le dossier d'Arcus, sous un autre nom.",
        "Start Over" => "Repartir de zéro",
        "Opening the keyring…" => "Ouverture du trousseau…",
        "No passwords yet" => "Aucun mot de passe pour l'instant",
        "No password matches" => "Aucun mot de passe correspondant",
        "{} more. Search to find them." => "Encore {}. Utilisez la recherche pour les trouver.",
        "Delete the exported file?" => "Supprimer le fichier exporté ?",
        "{} passwords imported." => "{} mots de passe importés.",
        "{} were here already with another password, which stays." => "{} étaient déjà là avec un autre mot de passe, qui est conservé.",
        "{} lines had no website or no password." => "{} lignes n'avaient pas de site ou pas de mot de passe.",
        "{} holds them in plain text: anyone who opens it can read them." => "{} les contient en clair : toute personne qui l'ouvre peut les lire.",
        "Delete File" => "Supprimer le fichier",
        "Keep" => "Garder",
        "The file couldn't be deleted" => "Impossible de supprimer le fichier",
        "The exported file is deleted" => "Le fichier exporté est supprimé",
        "Show Password" => "Afficher le mot de passe",
        "Hide Password" => "Masquer le mot de passe",
        "Copy Password" => "Copier le mot de passe",
        "Copied the password" => "Mot de passe copié",
        "Delete Password" => "Supprimer le mot de passe",
        "Delete this password?" => "Supprimer ce mot de passe ?",

        "12 hours" => "12 heures",
        "24 hours" => "24 heures",
        "7 days" => "7 jours",
        "30 days" => "30 jours",
        "90 days" => "90 jours",
        "180 days" => "180 jours",
        "Never" => "Jamais",
        "Theme" => "Thème",
        "For Arcus and for the websites that have both." => "Pour Arcus et pour les sites qui proposent les deux.",
        "Light" => "Clair",
        "Dark" => "Sombre",
        "Colors of {}" => "Couleurs de {}",
        "Every space has its own." => "Chaque espace a les siennes.",
        "Sidebar" => "Barre latérale",
        "On hover, it comes out at the left edge of the window." => "Au survol, elle apparaît au bord gauche de la fenêtre.",
        "Always Shown" => "Toujours visible",
        "On Hover" => "Au survol",
        "Hidden" => "Masquée",
        "Choose a space to change it. The arrows change the order." => "Choisissez un espace pour le modifier. Les flèches changent l'ordre.",
        "Move Up" => "Monter",
        "Move Down" => "Descendre",
        "Icon" => "Icône",
        "Pick one, or type any emoji." => "Choisissez-en une, ou saisissez un emoji.",
        "Emoji" => "Emoji",
        "Colors" => "Couleurs",
        "Browsing history" => "Historique de navigation",
        "No page is kept." => "Aucune page enregistrée.",
        "1 page, kept on this computer." => "1 page, gardée sur cet ordinateur.",
        "{} pages, kept on this computer." => "{} pages, gardées sur cet ordinateur.",
        "Clear History…" => "Effacer l'historique…",
        "Site permissions" => "Autorisations des sites",
        "No site has asked for anything yet." => "Aucun site n'a encore rien demandé.",
        "What you answered when they asked. Remove a site to have it ask again." => "Vos réponses à leurs demandes. Retirez un site pour qu'il redemande.",
        "Allowed: {}" => "Autorisé : {}",
        "Not allowed: {}" => "Non autorisé : {}",
        "Ask Again" => "Redemander",
        "Microphone" => "Micro",
        "Camera" => "Caméra",
        "Location" => "Position",
        "Notifications" => "Notifications",
        "Clipboard" => "Presse-papiers",
        "MIDI devices" => "Appareils MIDI",
        "Several downloads" => "Téléchargements multiples",
        "Screens" => "Écrans",
        "Local network" => "Réseau local",
        "Other apps" => "Autres applications",
        "Other" => "Autre",
        "Keeps the key that encrypts your cookies. Applies after a restart." => "Garde la clé qui chiffre vos cookies. S'applique après un redémarrage.",
        "Go to a tab" => "Aller à un onglet",
        "Go to a space" => "Aller à un espace",
        "A browser with its tabs in a sidebar, for Linux and Windows." => "Un navigateur avec ses onglets dans une barre latérale, pour Linux et Windows.",
        "Version" => "Version",
        "Your data" => "Vos données",
        "License" => "Licence",
        "Copy Details" => "Copier les détails",
        "Copied the details" => "Détails copiés",
        "Source Code" => "Code source",
        "Report a Bug" => "Signaler un bug",
        "A port of Cra by Victor Kildahl and its contributors." => "Un portage de Cra, de Victor Kildahl et ses contributeurs.",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{actions, internal::SettingsPage};

    #[test]
    fn commands_and_pages_are_translated() {
        for name in actions::ALL.iter().map(|info| info.name).chain(SettingsPage::ALL.map(SettingsPage::title)) {
            assert!(french(name).is_some(), "{name} has no French");
        }
    }

    #[test]
    fn gaps_survive_the_translation() {
        for text in ["Search {}", "Move to {}", "Delete {}?", "{} matches", "{} wants to {what}", "Sign in to {}", "Sign in to the proxy {}", "Colors of {}", "{} pages, kept on this computer.", "{} bookmarks imported", "Read and change what is on {}", "Use Chromium's permission \"{}\"", "Add {}?", "Remove {}?", "{} is ready", "Save the password of {} on {what}?", "Update the password of {} on {what}?", "{} passwords imported."] {
            let french = french(text).unwrap();
            assert_eq!(french.matches("{}").count(), 1, "{text}");
            assert_eq!(french.contains("{what}"), text.contains("{what}"), "{text}");
        }
    }

    #[test]
    fn days() {
        let date = |day| NaiveDate::from_ymd_opt(2026, 12, day).unwrap();
        assert_eq!(day(date(23), date(23)), "Today");
        assert_eq!(day(date(22), date(23)), "Yesterday");
        assert_eq!(day(date(1), date(23)), "Tuesday, December 1, 2026");
    }

    #[test]
    fn sizes() {
        for (bytes, text) in [(0, "0 B"), (999, "999 B"), (1_500, "1.5 KB"), (12_340_000, "12.3 MB"), (240_000_000, "240 MB"), (3_000_000_000, "3.0 GB")] {
            assert_eq!(size(bytes), text);
        }
    }

    #[test]
    fn tags() {
        assert_eq!(Language::System.tag("fr_FR.UTF-8"), "fr-FR");
        assert_eq!(Language::System.tag("C.UTF-8"), "en-US");
        assert_eq!(Language::System.tag(""), "en-US");
        assert_eq!(Language::French.tag("fr_CA.UTF-8"), "fr-CA");
        assert_eq!(Language::French.tag("en_US.UTF-8"), "fr-FR");
        assert_eq!(Language::English.tag("fr_FR.UTF-8"), "en-US");
    }

    #[test]
    fn websites_get_the_language_then_english() {
        assert_eq!(accepted("fr-FR"), "fr-FR,fr,en-US,en");
        assert_eq!(accepted("en-US"), "en-US,en");
        assert_eq!(accepted("en-GB"), "en-GB,en");
        assert_eq!(accepted("de"), "de,en-US,en");
    }
}
