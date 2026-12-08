//! Every sentence a notice can show, keyed by kind, in English and French. Nothing else in the
//! server writes notice text: producers pick a kind and pass parameters, and the text is built
//! here when a notice is stored and again, in the reader's language, when it is read.
//!
//! Parameters are written `{name}` and come from the notice's `data` object. A parameter that is
//! missing reads as an empty string. Texts never carry flags, passwords or another player's name.
//! Player-facing texts say "VPN" or "VPN server", never "lab host"; only the admin kinds
//! (`lab_host_*`) name lab hosts. A warning always says what to do next.

use serde_json::{Map, Value};

/// The language a notice is read in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Lang {
    #[default]
    En,
    Fr,
}

impl Lang {
    /// `fr` (or `fr-FR` and the like) is French, anything else English.
    pub fn parse(raw: Option<&str>) -> Lang {
        match raw.map(|r| r.trim().to_ascii_lowercase()) {
            Some(r) if r == "fr" || r.starts_with("fr-") || r.starts_with("fr_") => Lang::Fr,
            _ => Lang::En,
        }
    }
}

/// The words of one kind in one language. An empty `action` means the default action label.
pub struct Lines {
    pub title: &'static str,
    pub body: &'static str,
    pub action: &'static str,
}

pub struct Text {
    pub kind: &'static str,
    pub en: Lines,
    pub fr: Lines,
}

const fn l(title: &'static str, body: &'static str, action: &'static str) -> Lines {
    Lines {
        title,
        body,
        action,
    }
}

/// The table. Kept sorted by theme, not by name; `find` scans it, which is cheap at this size.
pub const TEXTS: &[Text] = &[
    // Fair play
    Text {
        kind: "flag_sharing_warning",
        en: l(
            "Flag sharing warning",
            "A flag was shared in {event} and you were involved. Flags are personal; another case can get you disqualified.",
            "Read the rules",
        ),
        fr: l(
            "Avertissement : partage de flag",
            "Un flag a été partagé dans {event} et vous êtes concerné. Les flags sont personnels ; un nouveau cas peut entraîner votre disqualification.",
            "Lire le règlement",
        ),
    },
    Text {
        kind: "flag_sharing_banned",
        en: l(
            "Account banned for flag sharing",
            "You were banned for repeated flag sharing in {event}.",
            "",
        ),
        fr: l(
            "Compte banni pour partage de flags",
            "Vous avez été banni pour partage répété de flags dans {event}.",
            "",
        ),
    },
    Text {
        kind: "flag_sharing_disqualified",
        en: l(
            "Disqualified for flag sharing",
            "You were removed from {event} for repeated flag sharing.",
            "",
        ),
        fr: l(
            "Disqualifié pour partage de flags",
            "Vous avez été retiré de {event} pour partage répété de flags.",
            "",
        ),
    },
    // Rounds
    Text {
        kind: "round_advanced",
        en: l(
            "You are in the next round",
            "You continue after {round}. {next} is next. Good luck.",
            "Open the event",
        ),
        fr: l(
            "Vous passez au tour suivant",
            "Vous continuez après {round}. {next} est la suite. Bonne chance.",
            "Ouvrir l'événement",
        ),
    },
    Text {
        kind: "round_out",
        en: l(
            "You are not continuing",
            "You do not continue after {round}. The challenges are locked for you, and you stay on the scoreboard. Please leave your seat for the others.",
            "See the scoreboard",
        ),
        fr: l(
            "Vous ne continuez pas",
            "Vous ne continuez pas après {round}. Les défis sont verrouillés pour vous et vous restez au classement. Merci de libérer votre place.",
            "Voir le classement",
        ),
    },
    // Instances
    Text {
        kind: "instance_stopped_on_solve",
        en: l(
            "Instance stopped",
            "You solved {challenge}, so its instance was stopped to free resources.",
            "",
        ),
        fr: l(
            "Instance arrêtée",
            "Vous avez résolu {challenge} : son instance a été arrêtée pour libérer des ressources.",
            "",
        ),
    },
    Text {
        kind: "instance_expiring",
        en: l(
            "Instance stops soon",
            "{challenge} stops in {minutes} minutes. Save your work.",
            "Open challenge",
        ),
        fr: l(
            "Instance bientôt arrêtée",
            "{challenge} s'arrête dans {minutes} minutes. Sauvegardez votre travail.",
            "Ouvrir le défi",
        ),
    },
    Text {
        kind: "instance_expired",
        en: l(
            "Instance expired",
            "{challenge} reached its time limit and stopped. Start it again if needed.",
            "Open challenge",
        ),
        fr: l(
            "Instance expirée",
            "{challenge} a atteint sa limite de temps. Relancez-la si besoin.",
            "Ouvrir le défi",
        ),
    },
    Text {
        kind: "instance_stopped_by_admin",
        en: l(
            "Instance stopped by an organizer",
            "An organizer stopped {challenge}. You can start it again.",
            "Open challenge",
        ),
        fr: l(
            "Instance arrêtée par un organisateur",
            "Un organisateur a arrêté {challenge}. Vous pouvez la relancer.",
            "Ouvrir le défi",
        ),
    },
    Text {
        kind: "instance_failed",
        en: l(
            "Instance could not start",
            "{challenge} could not start. Try again in a few minutes.",
            "Open challenge",
        ),
        fr: l(
            "L'instance n'a pas pu démarrer",
            "{challenge} n'a pas pu démarrer. Réessayez dans quelques minutes.",
            "Ouvrir le défi",
        ),
    },
    // VPN (player side; never says lab host)
    Text {
        kind: "host_assigned",
        en: l(
            "VPN server assigned",
            "You play on VPN {host}. Download your VPN profile.",
            "Open event",
        ),
        fr: l(
            "Serveur VPN attribué",
            "Vous jouez sur le VPN {host}. Téléchargez votre profil VPN.",
            "Ouvrir l'événement",
        ),
    },
    Text {
        kind: "host_switched",
        en: l(
            "Your VPN changed",
            "Your VPN for {event} moved to {host}. Download your new VPN profile and reconnect.",
            "Open event",
        ),
        fr: l(
            "Votre VPN a changé",
            "Votre VPN pour {event} est passé sur {host}. Téléchargez votre nouveau profil VPN et reconnectez-vous.",
            "Ouvrir l'événement",
        ),
    },
    Text {
        kind: "host_full_switch",
        en: l(
            "Your VPN is full",
            "Your current VPN is full. Switch to another VPN to start this challenge.",
            "Switch VPN",
        ),
        fr: l(
            "Votre VPN est plein",
            "Votre VPN actuel est plein. Passez sur un autre VPN pour lancer ce défi.",
            "Changer de VPN",
        ),
    },
    Text {
        kind: "all_hosts_full",
        en: l(
            "All VPNs are full",
            "All VPNs are full right now. Try again in a few minutes.",
            "",
        ),
        fr: l(
            "Tous les VPN sont pleins",
            "Tous les VPN sont pleins pour le moment. Réessayez dans quelques minutes.",
            "",
        ),
    },
    Text {
        kind: "vpn_profile_changed",
        en: l(
            "VPN profile changed",
            "Your VPN profile was replaced. Download the new one.",
            "Open event",
        ),
        fr: l(
            "Profil VPN modifié",
            "Votre profil VPN a été remplacé. Téléchargez le nouveau.",
            "Ouvrir l'événement",
        ),
    },
    Text {
        kind: "vpn_profile_revoked",
        en: l(
            "VPN profile revoked",
            "Your VPN profile no longer works. Download a new one.",
            "Open event",
        ),
        fr: l(
            "Profil VPN révoqué",
            "Votre profil VPN ne fonctionne plus. Téléchargez-en un nouveau.",
            "Ouvrir l'événement",
        ),
    },
    // Lab hosts (admin side)
    Text {
        kind: "lab_host_down",
        en: l(
            "Lab host down",
            "Lab host {host} does not answer. Instances on it cannot start or be reached. Check the machine and its agent.",
            "Open lab hosts",
        ),
        fr: l(
            "Lab host hors ligne",
            "Le lab host {host} ne répond pas. Ses instances ne peuvent ni démarrer ni être jointes. Vérifiez la machine et son agent.",
            "Ouvrir les lab hosts",
        ),
    },
    Text {
        kind: "lab_host_warning",
        en: l(
            "Lab host under load",
            "Lab host {host} is at {percent} percent of its capacity. Add capacity or move events to another lab host.",
            "Open lab hosts",
        ),
        fr: l(
            "Lab host chargé",
            "Le lab host {host} est à {percent} pour cent de sa capacité. Ajoutez de la capacité ou déplacez des événements vers un autre lab host.",
            "Ouvrir les lab hosts",
        ),
    },
    Text {
        kind: "lab_host_critical",
        en: l(
            "Lab host nearly full",
            "Lab host {host} is at {percent} percent of its capacity. New instances will soon be refused: add capacity now.",
            "Open lab hosts",
        ),
        fr: l(
            "Lab host presque plein",
            "Le lab host {host} est à {percent} pour cent de sa capacité. Les nouvelles instances seront bientôt refusées : ajoutez de la capacité maintenant.",
            "Ouvrir les lab hosts",
        ),
    },
    Text {
        kind: "lab_host_recovered",
        en: l(
            "Lab host back to normal",
            "Lab host {host} answers again and is out of its critical range, at {percent} percent.",
            "Open lab hosts",
        ),
        fr: l(
            "Lab host revenu à la normale",
            "Le lab host {host} répond de nouveau et n'est plus dans sa zone critique, à {percent} pour cent.",
            "Ouvrir les lab hosts",
        ),
    },
    // Events
    Text {
        kind: "event_started",
        en: l(
            "{event} has started",
            "Challenges are open. Good luck.",
            "Open event",
        ),
        fr: l(
            "{event} a commencé",
            "Les défis sont ouverts. Bonne chance.",
            "Ouvrir l'événement",
        ),
    },
    Text {
        kind: "event_paused",
        en: l(
            "{event} is paused",
            "Play is on hold. You will be told when it resumes.",
            "",
        ),
        fr: l(
            "{event} est en pause",
            "Le jeu est suspendu. Vous serez prévenu de la reprise.",
            "",
        ),
    },
    Text {
        kind: "event_resumed",
        en: l("{event} has resumed", "Play is open again.", "Open event"),
        fr: l(
            "{event} a repris",
            "Le jeu est de nouveau ouvert.",
            "Ouvrir l'événement",
        ),
    },
    Text {
        kind: "event_ended",
        en: l(
            "{event} has ended",
            "Submissions are closed. The final scoreboard is on the event page.",
            "See scoreboard",
        ),
        fr: l(
            "{event} est terminé",
            "Les soumissions sont fermées. Le classement final est sur la page de l'événement.",
            "Voir le classement",
        ),
    },
    Text {
        kind: "scoreboard_frozen",
        en: l(
            "Scoreboard freeze in {event}",
            "The scoreboard of {event} will freeze before the end.",
            "",
        ),
        fr: l(
            "Gel du classement dans {event}",
            "Le classement de {event} sera gelé avant la fin.",
            "",
        ),
    },
    Text {
        kind: "rules_changed",
        en: l(
            "Rules updated for {event}",
            "The organizers changed the rules. Read them again on the event page.",
            "Read the rules",
        ),
        fr: l(
            "Règlement mis à jour pour {event}",
            "Les organisateurs ont modifié le règlement. Relisez-le sur la page de l'événement.",
            "Lire le règlement",
        ),
    },
    // Challenges and scores
    Text {
        kind: "challenge_released",
        en: l(
            "New challenge: {challenge}",
            "{challenge} is now open in {event}.",
            "Open challenge",
        ),
        fr: l(
            "Nouveau défi : {challenge}",
            "{challenge} est maintenant ouvert dans {event}.",
            "Ouvrir le défi",
        ),
    },
    Text {
        kind: "challenge_updated",
        en: l(
            "Challenge updated: {challenge}",
            "{challenge} in {event} was changed. Read its description again before you continue.",
            "Open challenge",
        ),
        fr: l(
            "Défi modifié : {challenge}",
            "{challenge} dans {event} a été modifié. Relisez sa description avant de continuer.",
            "Ouvrir le défi",
        ),
    },
    Text {
        kind: "challenge_points_changed",
        en: l(
            "Points changed: {challenge}",
            "{challenge} is now worth {points} points (was {was}).",
            "Open challenge",
        ),
        fr: l(
            "Points modifiés : {challenge}",
            "{challenge} vaut maintenant {points} points (avant : {was}).",
            "Ouvrir le défi",
        ),
    },
    Text {
        kind: "participant_added",
        en: l(
            "Added to {event}",
            "An organizer registered you in {event}.",
            "Open event",
        ),
        fr: l(
            "Ajouté à {event}",
            "Un organisateur vous a inscrit à {event}.",
            "Ouvrir l'événement",
        ),
    },
    Text {
        kind: "participant_removed",
        en: l("Removed from {event}", "You were removed from {event}.", ""),
        fr: l("Retiré de {event}", "Vous avez été retiré de {event}.", ""),
    },
    Text {
        kind: "challenge_retired",
        en: l(
            "Challenge retired: {challenge}",
            "{challenge} in {event} no longer accepts flags.",
            "",
        ),
        fr: l(
            "Défi retiré : {challenge}",
            "{challenge} dans {event} n'accepte plus de flags.",
            "",
        ),
    },
    Text {
        kind: "points_changed",
        en: l(
            "Your points changed",
            "Your score in {event} changed by {points} points.",
            "See scoreboard",
        ),
        fr: l(
            "Vos points ont changé",
            "Votre score dans {event} a changé de {points} points.",
            "Voir le classement",
        ),
    },
    Text {
        kind: "solve_revoked",
        en: l(
            "Solves revoked",
            "{count} of your solves in {event} were revoked.",
            "See scoreboard",
        ),
        fr: l(
            "Résolutions annulées",
            "{count} de vos résolutions dans {event} ont été annulées.",
            "Voir le classement",
        ),
    },
    // Teams
    Text {
        kind: "team_invited",
        en: l(
            "Team invitation",
            "You were invited to join {team}. Open My team to answer.",
            "Open My team",
        ),
        fr: l(
            "Invitation d'équipe",
            "Vous êtes invité à rejoindre {team}. Ouvrez Mon équipe pour répondre.",
            "Ouvrir Mon équipe",
        ),
    },
    Text {
        kind: "team_joined",
        en: l(
            "New team member",
            "A new member joined {team}.",
            "Open My team",
        ),
        fr: l(
            "Nouveau membre",
            "Un nouveau membre a rejoint {team}.",
            "Ouvrir Mon équipe",
        ),
    },
    Text {
        kind: "team_left",
        en: l(
            "A member left your team",
            "A member left {team}.",
            "Open My team",
        ),
        fr: l(
            "Un membre a quitté votre équipe",
            "Un membre a quitté {team}.",
            "Ouvrir Mon équipe",
        ),
    },
    Text {
        kind: "team_kicked",
        en: l(
            "Removed from your team",
            "You were removed from {team}. Create a team or join another one with an invite code.",
            "Open My team",
        ),
        fr: l(
            "Retiré de votre équipe",
            "Vous avez été retiré de {team}. Créez une équipe ou rejoignez-en une autre avec un code d'invitation.",
            "Ouvrir Mon équipe",
        ),
    },
    Text {
        kind: "team_captain_changed",
        en: l(
            "New team captain",
            "{team} has a new captain.",
            "Open My team",
        ),
        fr: l(
            "Nouveau capitaine",
            "{team} a un nouveau capitaine.",
            "Ouvrir Mon équipe",
        ),
    },
    // Account
    Text {
        kind: "account_role_changed",
        en: l("Your role changed", "Your account role is now {role}.", ""),
        fr: l(
            "Votre rôle a changé",
            "Le rôle de votre compte est maintenant {role}.",
            "",
        ),
    },
    Text {
        kind: "lab_host_lacks_tag",
        en: l(
            "A lab host can't run {tag}",
            "{host} has no {tag} tag, so a player on it cannot start {challenge} in {event}. Give it the tag, or take the host out of the event.",
            "",
        ),
        fr: l(
            "Un hôte de lab ne peut pas exécuter {tag}",
            "{host} n'a pas l'étiquette {tag}: un joueur placé dessus ne peut pas démarrer {challenge} dans {event}. Ajoutez l'étiquette, ou retirez l'hôte de l'événement.",
            "",
        ),
    },
    Text {
        kind: "lab_host_refused",
        en: l(
            "A lab host refused to start an instance",
            "{host} refused {challenge} in {event}: {reason}",
            "",
        ),
        fr: l(
            "Un hôte de lab a refusé de démarrer une instance",
            "{host} a refusé {challenge} dans {event}: {reason}",
            "",
        ),
    },
    Text {
        kind: "cannot_submit_flag",
        en: l("Not allowed", "Your role can't submit flags.", ""),
        fr: l(
            "Non autorisé",
            "Votre rôle ne peut pas soumettre de flags.",
            "",
        ),
    },
    Text {
        kind: "cannot_start_instance",
        en: l("Not allowed", "Your role can't start instances.", ""),
        fr: l(
            "Non autorisé",
            "Votre rôle ne peut pas démarrer d'instances.",
            "",
        ),
    },
    Text {
        kind: "account_password_changed",
        en: l(
            "Password changed",
            "Your password was changed. If this was not you, contact the organizers.",
            "",
        ),
        fr: l(
            "Mot de passe modifié",
            "Votre mot de passe a été modifié. Si ce n'était pas vous, contactez les organisateurs.",
            "",
        ),
    },
    // Help requests to the organizers
    Text {
        kind: "ticket_reply",
        en: l(
            "The organizers answered",
            "You have a reply to your report. Open Help to read it.",
            "Open Help",
        ),
        fr: l(
            "Les organisateurs ont répondu",
            "Vous avez une réponse à votre signalement. Ouvrez l'aide pour la lire.",
            "Ouvrir l'aide",
        ),
    },
    Text {
        kind: "ticket_resolved",
        en: l(
            "Your report is resolved",
            "The organizers marked your report as resolved. It stays in your history, and you can reopen it for two days.",
            "Open Help",
        ),
        fr: l(
            "Votre signalement est résolu",
            "Les organisateurs ont marqué votre signalement comme résolu. Il reste dans votre historique et vous pouvez le rouvrir pendant deux jours.",
            "Ouvrir l'aide",
        ),
    },
    Text {
        kind: "ticket_new",
        en: l(
            "New player report",
            "A player needs help. Open the inbox and take the report.",
            "Open the inbox",
        ),
        fr: l(
            "Nouveau signalement",
            "Un joueur a besoin d'aide. Ouvrez la boîte et prenez le signalement.",
            "Ouvrir la boîte",
        ),
    },
    Text {
        kind: "ticket_escalated",
        en: l(
            "A report was forwarded to the admins",
            "A referee or monitor could not resolve a player report and forwarded it. Open the inbox and take it.",
            "Open the report",
        ),
        fr: l(
            "Un signalement vous est transmis",
            "Un arbitre ou un moniteur n'a pas pu résoudre un signalement et vous le transmet. Ouvrez la boîte et prenez-le.",
            "Ouvrir le signalement",
        ),
    },
    Text {
        kind: "ticket_player_reply",
        en: l(
            "A player answered",
            "A player replied on a report you took. Open it and answer.",
            "Open the report",
        ),
        fr: l(
            "Un joueur a répondu",
            "Un joueur a répondu à un signalement que vous avez pris. Ouvrez-le et répondez.",
            "Ouvrir le signalement",
        ),
    },
    Text {
        kind: "account_banned",
        en: l(
            "Account banned",
            "Your account is banned. Contact the organizers if you think this is a mistake.",
            "",
        ),
        fr: l(
            "Compte banni",
            "Votre compte est banni. Contactez les organisateurs si vous pensez qu'il s'agit d'une erreur.",
            "",
        ),
    },
    Text {
        kind: "account_unbanned",
        en: l(
            "Ban lifted",
            "Your account is active again. You can sign in and play.",
            "",
        ),
        fr: l(
            "Bannissement levé",
            "Votre compte est de nouveau actif. Vous pouvez vous connecter et jouer.",
            "",
        ),
    },
    Text {
        kind: "account_disqualified",
        en: l(
            "Disqualified from {event}",
            "You were disqualified from {event}.",
            "",
        ),
        fr: l(
            "Disqualifié de {event}",
            "Vous avez été disqualifié de {event}.",
            "",
        ),
    },
    Text {
        kind: "account_reinstated",
        en: l(
            "Back in {event}",
            "An organizer reinstated you in {event}. Your solves count again.",
            "Open event",
        ),
        fr: l(
            "De retour dans {event}",
            "Un organisateur vous a réintégré dans {event}. Vos résolutions comptent de nouveau.",
            "Ouvrir l'événement",
        ),
    },
    // Matches
    Text {
        kind: "match_scheduled",
        en: l(
            "Match scheduled",
            "Your match in {tournament} is set for {time}.",
            "Open match",
        ),
        fr: l(
            "Match programmé",
            "Votre match dans {tournament} est prévu le {time}.",
            "Ouvrir le match",
        ),
    },
    Text {
        kind: "match_rescheduled",
        en: l(
            "Match moved",
            "Your match in {tournament} moved to {time}.",
            "Open match",
        ),
        fr: l(
            "Match déplacé",
            "Votre match dans {tournament} a été déplacé au {time}.",
            "Ouvrir le match",
        ),
    },
    Text {
        kind: "match_starting_soon",
        en: l(
            "Match starting soon",
            "Your match in {tournament} starts in {minutes} minutes.",
            "Open match",
        ),
        fr: l(
            "Le match commence bientôt",
            "Votre match dans {tournament} commence dans {minutes} minutes.",
            "Ouvrir le match",
        ),
    },
    Text {
        kind: "match_result",
        en: l(
            "Match result",
            "A result was recorded for your match in {tournament}: {score}.",
            "Open match",
        ),
        fr: l(
            "Résultat du match",
            "Un résultat a été enregistré pour votre match dans {tournament} : {score}.",
            "Ouvrir le match",
        ),
    },
    Text {
        kind: "match_forfeit",
        en: l(
            "Match decided by forfeit",
            "Your match in {tournament} was decided by forfeit.",
            "Open match",
        ),
        fr: l(
            "Match décidé par forfait",
            "Votre match dans {tournament} a été décidé par forfait.",
            "Ouvrir le match",
        ),
    },
    Text {
        kind: "team_advanced",
        en: l(
            "You advanced",
            "You won your match in {tournament} and move on to the next round.",
            "Open tournament",
        ),
        fr: l(
            "Vous êtes qualifié",
            "Vous avez gagné votre match dans {tournament} et passez au tour suivant.",
            "Ouvrir le tournoi",
        ),
    },
    // Organizer words and the platform itself
    Text {
        kind: "announcement",
        en: l("{title}", "{body}", ""),
        fr: l("{title}", "{body}", ""),
    },
    Text {
        kind: "round_started",
        en: l(
            "Round {round} has started",
            "Your match in {tournament} is open now. You have {minutes} minutes: the clock is already running.",
            "Open match",
        ),
        fr: l(
            "La manche {round} a commencé",
            "Votre match dans {tournament} est ouvert. Vous avez {minutes} minutes : le temps est déjà lancé.",
            "Ouvrir le match",
        ),
    },
    Text {
        kind: "rounds_by_hand",
        en: l(
            "Rounds in {tournament} now start on a signal",
            "Organizers now start each round. Your next match opens then.",
            "Open the tournament",
        ),
        fr: l(
            "Les manches de {tournament} démarrent désormais sur signal",
            "Les organisateurs lancent désormais chaque manche. Votre prochain match s'ouvrira alors.",
            "Ouvrir le tournoi",
        ),
    },
    Text {
        kind: "round_ready",
        en: l(
            "Round {round} is ready to start",
            "{count} match(es) of round {round} in {tournament} have both players and wait for you to start the round.",
            "Start the round",
        ),
        fr: l(
            "La manche {round} peut commencer",
            "{count} match(s) de la manche {round} dans {tournament} ont leurs deux joueurs et attendent que vous lanciez la manche.",
            "Lancer la manche",
        ),
    },
    Text {
        kind: "match_needs_decision",
        en: l(
            "A match needs your decision",
            "{teams} in {tournament} ended level at {score} and nobody can be told apart. Choose the winner.",
            "Decide",
        ),
        fr: l(
            "Un match attend votre décision",
            "{teams} dans {tournament} s'est terminé à égalité {score} sans départage possible. Choisissez le vainqueur.",
            "Décider",
        ),
    },
    Text {
        kind: "rate_limited",
        en: l(
            "Slow down",
            "Too many requests in a short time. Wait {seconds} seconds, then try again.",
            "",
        ),
        fr: l(
            "Ralentissez",
            "Trop de requêtes en peu de temps. Attendez {seconds} secondes, puis réessayez.",
            "",
        ),
    },
];

pub fn find(kind: &str) -> Option<&'static Text> {
    TEXTS.iter().find(|t| t.kind == kind)
}

/// A notice's words in one language, with the parameters filled in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rendered {
    pub title: String,
    pub body: String,
    /// The label of the action button, empty when there is no link to act on.
    pub action: String,
}

/// Builds the words of `kind` from `data`. Unknown kinds give none, so the caller can refuse them.
pub fn render(kind: &str, lang: Lang, data: &Value, has_link: bool) -> Option<Rendered> {
    let text = find(kind)?;
    let lines = match lang {
        Lang::En => &text.en,
        Lang::Fr => &text.fr,
    };
    let empty = Map::new();
    let params = data.as_object().unwrap_or(&empty);
    let action = if !has_link {
        String::new()
    } else if lines.action.is_empty() {
        match lang {
            Lang::En => "Open".to_owned(),
            Lang::Fr => "Ouvrir".to_owned(),
        }
    } else {
        lines.action.to_owned()
    };
    Some(Rendered {
        title: fill(lines.title, params),
        body: fill(lines.body, params),
        action,
    })
}

/// Replaces each `{name}` with the parameter's text. Only one pass, so a parameter's value that
/// itself contains braces is never expanded again.
fn fill(template: &str, params: &Map<String, Value>) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('}') {
            Some(end) if is_name(&after[..end]) => {
                out.push_str(&param_text(params.get(&after[..end])));
                rest = &after[end + 1..];
            }
            _ => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

fn is_name(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_lowercase() || c == '_')
}

fn param_text(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn every_kind_is_unique_and_has_both_languages() {
        for (i, t) in TEXTS.iter().enumerate() {
            assert!(
                TEXTS[i + 1..].iter().all(|o| o.kind != t.kind),
                "{} twice",
                t.kind
            );
            for lines in [&t.en, &t.fr] {
                assert!(!lines.title.is_empty(), "{} has no title", t.kind);
                assert!(!lines.body.is_empty(), "{} has no body", t.kind);
                for s in [lines.title, lines.body, lines.action] {
                    assert!(
                        !s.contains('\u{2014}') && !s.contains('\u{2013}'),
                        "{}: no dashes",
                        t.kind
                    );
                }
            }
        }
    }

    #[test]
    fn player_texts_never_say_lab_host() {
        for t in TEXTS.iter().filter(|t| !t.kind.starts_with("lab_host_")) {
            for lines in [&t.en, &t.fr] {
                let all = format!("{} {}", lines.title, lines.body).to_lowercase();
                assert!(!all.contains("lab host"), "{} says lab host", t.kind);
            }
        }
    }

    #[test]
    fn parameters_are_filled_once() {
        let r = render(
            "lab_host_warning",
            Lang::En,
            &json!({ "host": "{percent}", "percent": 91 }),
            false,
        )
        .unwrap();
        assert_eq!(
            r.body,
            "Lab host {percent} is at 91 percent of its capacity. Add capacity or move events to another lab host."
        );
        assert_eq!(r.action, "");
        let fr = render("event_started", Lang::Fr, &json!({ "event": "Cup" }), true).unwrap();
        assert_eq!(fr.title, "Cup a commencé");
        assert_eq!(fr.action, "Ouvrir l'événement");
        assert!(render("nope", Lang::En, &json!({}), false).is_none());
    }

    #[test]
    fn languages_parse_leniently() {
        assert_eq!(Lang::parse(Some("fr-FR")), Lang::Fr);
        assert_eq!(Lang::parse(Some("FR")), Lang::Fr);
        assert_eq!(Lang::parse(Some("de")), Lang::En);
        assert_eq!(Lang::parse(None), Lang::En);
    }
}
