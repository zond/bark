// ignore: unused_import
import 'package:intl/intl.dart' as intl;

import 'app_localizations.dart';

// ignore_for_file: type=lint

/// The translations for Swedish (`sv`).
class AppLocalizationsSv extends AppLocalizations {
  AppLocalizationsSv([String locale = 'sv']) : super(locale);

  @override
  String get contacts => 'Kontakter';

  @override
  String get myCard => 'Mitt kort';

  @override
  String get archived => 'Arkiverat';

  @override
  String get nearbyNodes => 'Noder i närheten';

  @override
  String get settings => 'Inställningar';

  @override
  String get manual => 'Handbok';

  @override
  String get usersChannel => 'Telegramkanal';

  @override
  String get undo => 'Ångra';

  @override
  String get conversationsNoBrowser => 'Ingen webbläsare att öppna sidan i';

  @override
  String get conversationsBackupTitle => 'Skriv ner dina 12 reservord';

  @override
  String get conversationsBackupWhy =>
      'Om du tappar bort telefonen ger de dig tillbaka din identitet på en ny.';

  @override
  String get conversationsNone =>
      'Inga samtal än. Lägg till en kontakt, eller visa ditt kort.';

  @override
  String conversationsArchived(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count arkiverade',
      one: '$count arkiverat',
    );
    return '$_temp0';
  }

  @override
  String get conversationsNew => 'Nytt samtal';

  @override
  String conversationsWasArchived(String name) {
    return '$name: samtalet arkiverat';
  }

  @override
  String conversationsYou(String text, String state) {
    return 'Du: $text, $state';
  }

  @override
  String get startTitle => 'Kom igång';

  @override
  String get startDone => 'Klart';

  @override
  String get startToDo => 'Att göra';

  @override
  String get startName => 'Ditt namn';

  @override
  String get startNameHow => 'Så att folk vet vem du är.';

  @override
  String get startNode => 'En nod';

  @override
  String get startNodeHow => 'Appen hittar en själv när den är i närheten.';

  @override
  String get startContact => 'Din första kontakt';

  @override
  String get startContactHow => 'Skanna personens kort, eller visa ditt.';

  @override
  String get startHelp =>
      'bark skickar meddelanden mellan telefoner via små radioenheter, som kallas noder, utan internet. För att börja behöver du ett namn, en nod inom Bluetooth-räckhåll och en kontakt att skriva till.\n\nHandboken, i menyn, förklarar resten.';

  @override
  String get startNameHelp =>
      'Ditt namn står på ditt kort, som du ger till dem som ska skriva till dig. Du kan ändra det i Inställningar.';

  @override
  String get startNodeHelp =>
      'En nod är en liten radio som bär dina meddelanden. Telefonen når den via Bluetooth, ett rum eller två bort.\n\nUtan egen nod använder appen själv en offentlig nod i närheten. För att använda din egen: Inställningar, Sök, sedan Parkoppla bredvid den, och skriv koden på dess skärm.';

  @override
  String get startContactHelp =>
      'För att skriva till någon behöver du personens kort, en QR-kod i deras app, och de behöver ditt för att svara.\n\nUnder Kontakter skannar du deras kort eller klistrar in ett de har skickat. Mitt kort visar ditt, att skanna eller dela.';

  @override
  String barHearsNoOne(String node) {
    return '$node hör ingen sedan uppdateringen';
  }

  @override
  String get barHearsNoOneWhy =>
      'Den nya programvaran kan ha slagit ut radion. Tryck för att gå tillbaka.';

  @override
  String barAppOut(int version) {
    return 'Appversion $version finns nu';
  }

  @override
  String get barTapToInstall => 'Tryck för att installera.';

  @override
  String get barDownloading => 'Laddar ner…';

  @override
  String barDownloadingPercent(int percent) {
    return 'Laddar ner… $percent %';
  }

  @override
  String get barDownloaded => 'Nedladdad. Tryck för att installera.';

  @override
  String get barDownloadFailed =>
      'Nedladdningen misslyckades. Tryck för att försöka igen.';

  @override
  String get barInstallerFailed =>
      'Installationen öppnades inte. Tryck för att försöka igen.';

  @override
  String barFirmwareOut(int version) {
    return 'Nodprogramvara $version finns nu';
  }

  @override
  String get barTapToUpdate => 'Tryck för att uppdatera noden.';

  @override
  String get barHide => 'Dölj';

  @override
  String get archivedNothing =>
      'Inget arkiverat. Svep ett samtal eller en kontakt åt sidan för att arkivera.';

  @override
  String get archivedConversations => 'Samtal';

  @override
  String get archivedUnarchive => 'Ta ur arkivet';

  @override
  String get cancel => 'Avbryt';

  @override
  String get save => 'Spara';

  @override
  String get notNow => 'Inte nu';

  @override
  String get timeJustNow => 'nyss';

  @override
  String timeMinutesAgo(int minutes) {
    return 'för $minutes min sedan';
  }

  @override
  String timeHoursAgo(int hours) {
    return 'för $hours tim sedan';
  }

  @override
  String timeDaysAgo(int days) {
    String _temp0 = intl.Intl.pluralLogic(
      days,
      locale: localeName,
      other: 'för $days dagar sedan',
      one: 'för $days dag sedan',
    );
    return '$_temp0';
  }

  @override
  String get timeNever => 'aldrig';

  @override
  String get timeToday => 'i dag';

  @override
  String get timeYesterday => 'i går';

  @override
  String get sentQueued => 'väntar på en nod';

  @override
  String get sentWriting => 'lämnas över till noden';

  @override
  String get sentTaken => 'skickat ut i nätet';

  @override
  String get sentBusyNow => 'nätet är upptaget, skickar igen nu';

  @override
  String sentBusyIn(String wait) {
    return 'nätet är upptaget, skickar igen om $wait';
  }

  @override
  String get sentRefused => 'avvisat av noden';

  @override
  String get sentNoNeighbour =>
      'noden hör ingen annan, skickar när den gör det';

  @override
  String get sentNoPath => 'ingen väg hittades';

  @override
  String sentPartsSent(int taken, int total) {
    return '$taken av $total skickade';
  }

  @override
  String sentPartsArrived(int arrived, int total) {
    return '$arrived av $total framme';
  }

  @override
  String sentPartProblem(int part, String state) {
    return 'del $part: $state';
  }

  @override
  String get sentQueuedHelp =>
      'Väntar i telefonen tills en nod är ansluten och kan ta emot det.';

  @override
  String get sentWritingHelp => 'Telefonen lämnar över det till noden.';

  @override
  String get sentTakenHelp =>
      'Noden har det och skickar det vidare. Två bockar visar att det nått mottagarens nod. En bock betyder inte att det gått förlorat: det beskedet kommer inte alltid tillbaka. Det kommer tillbaka om ingen väg dit hittas.';

  @override
  String get sentArrived => 'framme vid mottagarens nod';

  @override
  String get sentArrivedHome => 'framme vid mottagarens hem';

  @override
  String get sentArrivedHelp =>
      'Mottagarens nod tog emot det; deras telefon får det när den ansluter.';

  @override
  String get sentArrivedHomeHelp => 'Mottaget av hem';

  @override
  String get sentBusy => 'Nätet är upptaget';

  @override
  String get sentBusyHelp =>
      'Nätet lämnade tillbaka det för stunden. Appen skickar det igen av sig själv när väntetiden är slut.';

  @override
  String get sentNoNeighbourHelp =>
      'Noden hör ingen annan nod just nu. Appen skickar det igen av sig själv så fort noden hör en.';

  @override
  String get sentNoPathHelp =>
      'Nätet hittade ingen väg till mottagarens nod. Vägarna ändras.';

  @override
  String get sentNoPathAgainHelp =>
      'Skicka igen försöker en gång till; mottagaren ser det inte två gånger.';

  @override
  String get sentNotFound => 'mottagaren hittades inte';

  @override
  String get sentNotFoundHelp =>
      'Mottagarens nod tog inte emot det: den kan vara avstängd eller borta. Ibland nådde det fram en annan väg.';

  @override
  String get sentNotFoundAgainHelp =>
      'Försök igen senare med Skicka igen; mottagaren ser det inte två gånger.';

  @override
  String get sentAgainNoMore => 'Skickat maximalt antal gånger';

  @override
  String get sentRefusedHelp =>
      'Noden tar inte emot meddelandet som det är. Det beror på ett fel i appen eller noden. Avbryt tar bort det; Felsökning visar orsaken.';

  @override
  String get sentReaction => 'Mottagarens reaktion';

  @override
  String get sentReactionHelp =>
      'Emojin i meddelandets hörn, om mottagaren valde en.';

  @override
  String get receivedYourReaction => 'Din reaktion';

  @override
  String get receivedYourReactionHelp =>
      'Håll in ett meddelande för att reagera med en emoji eller kopiera det. Avsändaren ser reaktionen när den kommer fram. Välj en annan för att byta.';

  @override
  String get receivedFirst => 'Första meddelandet';

  @override
  String get receivedFirstHelp =>
      'Vem som helst med ditt kort kan ha skickat ett första meddelande, så det är inte säkert vem det här kommer från.';

  @override
  String get receivedMailbox => 'Från din brevlåda';

  @override
  String get receivedMailboxHelp =>
      'Det väntade på din hemnod, som skickade det vidare till dig.';

  @override
  String get receivedParts => 'Delar';

  @override
  String get receivedPartsHelp =>
      'Ett långt meddelande kommer i delar, i vilken ordning som helst. Kursiv stil står för en del som inte kommit än.';

  @override
  String get receivedTime => 'Tiden';

  @override
  String get receivedTimeHelp =>
      'När det kom. När det skrevs står under Det här meddelandet.';

  @override
  String get commonThisMessage => 'Det här meddelandet';

  @override
  String commonNotPaired(String reason) {
    return '$reason. Du är fortfarande gäst här.';
  }

  @override
  String commonPairingFailed(String error) {
    return 'Parkopplingen misslyckades: $error. Du är fortfarande gäst här.';
  }

  @override
  String commonGift(String name, String node) {
    return '$name gav dig ett hem på $node';
  }

  @override
  String get commonGiftTitle => 'Ett hem i gåva';

  @override
  String get commonGiftHelp =>
      'Ägaren till en hemnod har lagt till dig där. Om du använder det blir det ditt hem: det sparar meddelanden till dig medan du är borta, och ditt kort får hemmets adress, så dina kontakter får ditt nya kort.\n\nEtt hem du hade förut skickar dig din post och glömmer sedan bort dig.';

  @override
  String get commonUseGift => 'Använd det';

  @override
  String failed(String error) {
    return 'Misslyckades: $error';
  }

  @override
  String get commonHomeOffer =>
      'Inget hem än: vill du göra den här noden till ditt hem?';

  @override
  String get commonHomeOfferHelp =>
      'Ett hem sparar meddelanden till dig medan du är borta. Gör till hem parkopplar först telefonen med noden, med koden på nodens skärm.';

  @override
  String get setHome => 'Gör till hem';

  @override
  String get commonBluetoothSettings => 'Bluetooth-inställningar';

  @override
  String commonBluetoothSettingsFailed(String error) {
    return 'Det gick inte att öppna Bluetooth-inställningarna: $error';
  }

  @override
  String homeCheckWaiting(String wait) {
    return 'Väntar på svar från din hemnod, högst $wait';
  }

  @override
  String get homeCheckToGo => 'Väntar på att fråga ditt hem';

  @override
  String homeCheckOtherToGo(String node) {
    return 'Väntar på att fråga $node';
  }

  @override
  String get homeCheck => 'Hämta nu';

  @override
  String get commonCardNoHome => 'Ditt kort har ändrats: inget hem';

  @override
  String get commonCardNewHome => 'Ditt kort har ändrats: ny hemadress';

  @override
  String commonCardOld(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: 'Dina $count kontakter har det gamla.',
      one: 'Din kontakt har det gamla.',
    );
    return '$_temp0';
  }

  @override
  String get commonCardQueued => 'Ditt kort väntar på att skickas';

  @override
  String commonCardFailed(String error) {
    return 'Det gick inte att skicka kortet: $error';
  }

  @override
  String get commonSendCard => 'Skicka mitt kort';

  @override
  String get commonMyName => 'Mitt namn';

  @override
  String commonAbout(String title) {
    return 'Om $title';
  }

  @override
  String get commonWhyThisNode => 'Varför den här noden';

  @override
  String get commonWhyBluetooth =>
      'bark skickar meddelanden via en nod i närheten, med Bluetooth. Android frågar strax om lov.';

  @override
  String get commonContinue => 'Fortsätt';

  @override
  String get statusPublicNode => 'en publik nod';

  @override
  String statusLooking(String node) {
    return 'Inte ansluten. Letar efter $node; meddelanden väntar på telefonen';
  }

  @override
  String statusBluetoothOff(String node) {
    return 'Inte ansluten. Bluetooth är av: slå på det för att nå $node';
  }

  @override
  String get statusNotLooking =>
      'Inte ansluten. Meddelanden väntar på telefonen';

  @override
  String statusGuestFor30s(String node) {
    return 'Ansluten till $node som gäst i 30 s';
  }

  @override
  String statusGuestFor30sInstalling(String node, int version) {
    return 'Ansluten till $node som gäst i 30 s, version $version installeras';
  }

  @override
  String statusGuestFor30sUpdated(String node, int version) {
    return 'Ansluten till $node som gäst i 30 s, version $version är installerad';
  }

  @override
  String statusGuest(String node) {
    return 'Använder $node som gäst';
  }

  @override
  String statusGuestInstalling(String node, int version) {
    return 'Använder $node som gäst, version $version installeras';
  }

  @override
  String statusGuestUpdated(String node, int version) {
    return 'Använder $node som gäst, version $version är installerad';
  }

  @override
  String statusAtHome(String node) {
    return 'Ansluten till ditt hem, $node';
  }

  @override
  String statusAtHomeInstalling(String node, int version) {
    return 'Ansluten till ditt hem, $node, version $version installeras';
  }

  @override
  String statusAtHomeUpdated(String node, int version) {
    return 'Ansluten till ditt hem, $node, version $version är installerad';
  }

  @override
  String statusPaired(String node) {
    return 'Ansluten till $node, parkopplad';
  }

  @override
  String statusPairedInstalling(String node, int version) {
    return 'Ansluten till $node, parkopplad, version $version installeras';
  }

  @override
  String statusPairedUpdated(String node, int version) {
    return 'Ansluten till $node, parkopplad, version $version är installerad';
  }

  @override
  String statusHomeAt(String node) {
    return 'Hem: $node';
  }

  @override
  String statusStarting(String wait) {
    return 'Startar, $wait';
  }

  @override
  String get statusHearsNone =>
      'Hör ingen annan nod: meddelanden väntar i telefonen';

  @override
  String get statusHearsNoneNow => 'Hör ingen annan nod just nu';

  @override
  String get statusNoRelay =>
      'Inget relä inom räckhåll: meddelanden väntar i telefonen';

  @override
  String get statusNoRelayNow => 'Inget relä inom räckhåll';

  @override
  String get statusNoPlace =>
      'Ingen plats än: noden behöver en GPS-position eller en punkt på kartan innan den kan skicka.';

  @override
  String get nodeNoFlash =>
      'Minneskretsen fungerar inte. Ingen brevlåda eller uppdateringar på den här noden.';

  @override
  String statusHears(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: 'Hör $count noder',
      one: 'Hör 1 nod',
    );
    return '$_temp0';
  }

  @override
  String get signalUnknown => 'okänd signal';

  @override
  String get signalStrong => 'stark signal';

  @override
  String get signalFair => 'medelstark signal';

  @override
  String get signalWeak => 'svag signal';

  @override
  String connectionLostOne(String node) {
    return '$node känner inte igen den här telefonen: parkoppla med den igen i Inställningar.';
  }

  @override
  String connectionLostMany(String nodes) {
    return '$nodes känner inte igen den här telefonen: parkoppla med dem igen i Inställningar.';
  }

  @override
  String connectionUnservedOne(String node) {
    return '$node kan inte användas än: den eller appen behöver uppdateras. Tryck på den i Inställningar för att försöka igen.';
  }

  @override
  String connectionUnservedMany(String nodes) {
    return '$nodes kan inte användas än: de eller appen behöver uppdateras. Tryck på en av dem i Inställningar för att försöka igen.';
  }

  @override
  String get connectionAtHome =>
      'Ditt hem. Telefonen är ansluten så länge hemmet är inom räckhåll, så meddelanden kommer direkt, även när skärmen är släckt. Telefonen väljer alltid ditt hem i första hand.';

  @override
  String get connectionPaired =>
      'En nod du är parkopplad med. Telefonen är ansluten så länge noden är inom räckhåll.';

  @override
  String get connectionPairedNoHome =>
      'Eftersom du inte har något hem pekar ditt kort på den här noden så länge du använder den.';

  @override
  String get connectionPairedHome =>
      'Meddelanden till dig kommer hit från ditt hem av sig själva, ungefär tio minuter efter att du stannat någonstans.';

  @override
  String get connectionMovesHome =>
      'När ditt hem är inom räckhåll byter telefonen till det inom en minut.';

  @override
  String get connectionTappedGuest =>
      'Någon annans publika nod, som du valde. Den tar emot en gäst i taget och avslutar en gästs anslutning efter 30 sekunder; sedan väljer telefonen en nod själv.';

  @override
  String get connectionGuestWeak =>
      'Dina parkopplade noder hörs för svagt här, så telefonen använder den här publika noden tills den hör någon av dem bra.';

  @override
  String get connectionGuestAway =>
      'Ingen av dina parkopplade noder har varit inom räckhåll på 30 sekunder, så telefonen använder den här publika noden tills den hör någon av dem.';

  @override
  String get connectionGuestNoneNear =>
      'Ingen av dina noder är nära, så telefonen använder den här publika noden, som är någon annans.';

  @override
  String get connectionGuestVisits =>
      'Som gäst ansluter telefonen ungefär en gång i minuten, och direkt när du skickar. Svar på meddelanden som skickats härifrån kommer hit.';

  @override
  String get connectionBluetoothOff =>
      'Bluetooth är av. Meddelanden väntar på telefonen tills det är på och en nod är inom räckhåll.';

  @override
  String get connectionLookPublic =>
      'Ingen egen nod att använda, så telefonen letar var 15:e sekund efter en publik nod att använda som gäst.';

  @override
  String get connectionLookPaired =>
      'Telefonen letar var 15:e sekund efter dina parkopplade noder, ditt hem först. Hittar den ingen på 30 sekunder använder den så länge en publik nod som gäst.';

  @override
  String get connectionNotLooking =>
      'Telefonen letar inte: du stoppade sökningen, eller så får den inte använda Bluetooth än. Tryck på en nod i Inställningar för att ansluta.';

  @override
  String get notifyTextsArrive => 'Meddelanden kommer även med skärmen av';

  @override
  String get notifyChecks => 'Söker meddelanden med 1–10 minuters mellanrum';

  @override
  String get notifyOutInReach =>
      'Väntande meddelanden skickas när noden är inom räckhåll';

  @override
  String get notifyOutBluetooth =>
      'Väntande meddelanden skickas när Bluetooth är på';

  @override
  String get notifyUnnamed => 'Namnlös';

  @override
  String get notifyChannel => 'Meddelanden';

  @override
  String get notifyChannelAbout => 'Ett meddelande från en kontakt';

  @override
  String get notifyLinkChannel => 'Anslutning till noden';

  @override
  String get notifyLinkChannelAbout =>
      'Visas medan appen är ansluten till en nod eller letar efter den';

  @override
  String get you => 'Du';

  @override
  String get threadRemovedContact => 'Borttagen kontakt';

  @override
  String threadPartMissing(int part, int total) {
    return 'del $part av $total har inte kommit än';
  }

  @override
  String get threadUnverifiedMark =>
      'Ett första meddelande, som vem som helst kan ha skickat';

  @override
  String get threadToNode => 'Till nod';

  @override
  String get threadWhatMarksMean => 'Vad symbolerna betyder';

  @override
  String get threadSealed => 'Krypterat';

  @override
  String get threadSealedForThem => 'bara för mottagaren';

  @override
  String get threadSealedIntroOut => 'som ett första meddelande, med ditt kort';

  @override
  String get threadSealedForYou => 'av avsändaren, bara för dig';

  @override
  String get threadSealedIntroIn => 'för dig, som ett första meddelande';

  @override
  String get threadWritten => 'Skrivet';

  @override
  String get threadPartsHere => 'Mottagna delar';

  @override
  String threadPartsOf(int here, int total) {
    return '$here av $total';
  }

  @override
  String threadNotSent(String error) {
    return 'Inte skickat: $error';
  }

  @override
  String get threadNotWritten => 'Har inte skrivit än';

  @override
  String threadLastWrote(String ago) {
    return 'Skrev senast $ago';
  }

  @override
  String threadLastWroteHome(String ago) {
    return 'Skrev senast $ago, hemifrån';
  }

  @override
  String threadLastWroteAway(String ago) {
    return 'Skrev senast $ago, inte hemifrån';
  }

  @override
  String get threadRename => 'Byt namn';

  @override
  String get threadShareHome => 'Dela min hemnod';

  @override
  String get threadArchiveConversation => 'Arkivera samtalet';

  @override
  String contactArchived(String name) {
    return '$name: kontakten arkiverad';
  }

  @override
  String get threadArchiveContact => 'Arkivera kontakten';

  @override
  String threadRemoveTitle(String name) {
    return 'Ta bort $name?';
  }

  @override
  String get threadRemoveHow =>
      'Meddelandena blir kvar. Lägg till kortet igen om du vill skriva.';

  @override
  String get remove => 'Ta bort';

  @override
  String get threadRemoveContact => 'Ta bort kontakten';

  @override
  String get threadNotVerified =>
      'Inte verifierad än: det första svaret visar att det är rätt person.';

  @override
  String get threadIsArchived => 'Samtalet är arkiverat.';

  @override
  String get threadWasRemoved => 'Kontakten har tagits bort.';

  @override
  String threadNoNode(String name) {
    return 'Kortet från $name anger ingen nod än: be om ett nytt.';
  }

  @override
  String get threadTheirAppOld =>
      'Deras app är för gammal för att läsa dina meddelanden. Du kan skriva när de har uppdaterat den.';

  @override
  String get name => 'Namn';

  @override
  String threadParts(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count delar',
      one: '$count del',
    );
    return '$_temp0';
  }

  @override
  String threadTooManyParts(int count, int max) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count delar, högst $max',
      one: '$count del, högst $max',
    );
    return '$_temp0';
  }

  @override
  String get threadHint => 'Meddelande';

  @override
  String get threadSend => 'Skicka';

  @override
  String threadTheyReacted(String emoji) {
    return 'Mottagarens reaktion: $emoji';
  }

  @override
  String threadYouReacted(String emoji) {
    return 'Din reaktion: $emoji';
  }

  @override
  String get threadCopy => 'Kopiera text';

  @override
  String get threadToWhere => 'Dit personen var';

  @override
  String get threadToHome => 'Till personens hem';

  @override
  String get threadCancelSending => 'Avbryt sändningen';

  @override
  String get threadReact => 'Reagera';

  @override
  String get threadSendAgain => 'Skicka igen';

  @override
  String get threadTakenMark => 'Skickat ut i nätet';

  @override
  String threadReactionSeen(String name) {
    return '$name ser din reaktion på sitt meddelande när den har kommit fram.';
  }

  @override
  String get emojiSearch => 'Sök emoji på engelskt namn';

  @override
  String get emojiNone => 'Ingen emoji med det namnet.';

  @override
  String get emojiSmileys => 'Smileys och känslor';

  @override
  String get emojiPeople => 'Människor och kropp';

  @override
  String get emojiAnimals => 'Djur och natur';

  @override
  String get emojiFood => 'Mat och dryck';

  @override
  String get emojiTravel => 'Resor och platser';

  @override
  String get emojiActivities => 'Aktiviteter';

  @override
  String get emojiObjects => 'Föremål';

  @override
  String get emojiSymbols => 'Symboler';

  @override
  String get emojiFlags => 'Flaggor';

  @override
  String get sendNoReturnAddress => 'ingen svarsadress än';

  @override
  String sendNoAddress(String name) {
    return '$name har ingen adress än';
  }

  @override
  String get sendTheirAppOld => 'deras app är för gammal för att läsa det';

  @override
  String get sendAgainCardGrown =>
      'ditt kort har ändrats sedan du skrev det här, och texten får inte längre plats ihop med det. Skriv den igen';

  @override
  String sendTooLong(int count, int max) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: 'för långt: $count delar, högst $max',
      one: 'för långt: $count del, högst $max',
    );
    return '$_temp0';
  }

  @override
  String get sendCharTooLong => 'ett tecken är för långt för att skickas';

  @override
  String sendTextNoPath(String name) {
    return 'Ditt meddelande till $name hittade ingen väg.';
  }

  @override
  String sendTextNotFound(String name) {
    return 'Ditt meddelande hittade inte $name.';
  }

  @override
  String sendReactionNoPath(String emoji, String name) {
    return 'Din reaktion $emoji hittade ingen väg till $name.';
  }

  @override
  String sendCardNoPath(String name) {
    return 'Ditt kort hittade ingen väg till $name.';
  }

  @override
  String sendHomeNoPath(String name) {
    return 'Hemmet du gav $name hittade ingen väg fram.';
  }

  @override
  String sessionBadValue(String error) {
    return 'Noden skickade ett värde som appen inte kan läsa: $error';
  }

  @override
  String sessionReadFailed(String error) {
    return 'Det gick inte att läsa från noden: $error';
  }

  @override
  String get notConnected => 'inte ansluten';

  @override
  String sessionPairedOnly(String what) {
    return '$what är bara för den parkopplade telefonen';
  }

  @override
  String get sessionHomeTaken =>
      'Ditt hem sparar inte längre din post. Välj det igen i Inställningar.';

  @override
  String sendFailed(String error) {
    return 'Det gick inte att skicka: $error';
  }

  @override
  String get sessionConfirmFailed =>
      'Din post kunde inte markeras som läst på noden.';

  @override
  String sessionInboxFailed(String error) {
    return 'Det gick inte att läsa inkorgen: $error';
  }

  @override
  String sessionPlaceFailed(String error) {
    return 'Det gick inte att ange nodens plats: $error';
  }

  @override
  String get sessionNoNewMail => 'Ingen ny post';

  @override
  String sessionClockNone(String offset) {
    return 'ingen tid, tidszon $offset';
  }

  @override
  String sessionClockGps(String time, String offset) {
    return '$time från GPS, tidszon $offset';
  }

  @override
  String sessionClockPhone(String time, String offset) {
    return '$time från telefonen, tidszon $offset';
  }

  @override
  String get card => 'Kort';

  @override
  String get scanTheirCard => 'Skanna personens kort';

  @override
  String get contactsNone =>
      'Inga kontakter än. Tryck på Lägg till kontakt och skanna personens kort.';

  @override
  String contactsArchived(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count arkiverade',
      one: '$count arkiverad',
    );
    return '$_temp0';
  }

  @override
  String get contactsAdd => 'Lägg till kontakt';

  @override
  String get contactsNotVerified => 'Inte verifierad än';

  @override
  String get contactsHasHome => 'Har en hemnod';

  @override
  String get contactsTemporaryNoNode => 'tillfälligt: ingen känd nod än';

  @override
  String contactsTemporaryAt(String ago) {
    return 'tillfälligt: på noden som användes $ago';
  }

  @override
  String get contactsPasteHelp => 'Eller klistra in ett kort du har fått';

  @override
  String get homeNode => 'Hemnod';

  @override
  String get contactsNoHomeNoNode => 'ingen än: be om ett nytt kort';

  @override
  String get contactsNoHomeTemporary => 'ingen: ett tillfälligt kort';

  @override
  String contactsBadPaste(String error, String prefix) {
    return '$error. Klistra in ett kort: det börjar med $prefix';
  }

  @override
  String contactsUnnamed(String start) {
    return 'Namnlös ($start…)';
  }

  @override
  String get cardShare => 'Dela';

  @override
  String cardShareFailed(String error) {
    return 'Det gick inte att dela: $error';
  }

  @override
  String get nameNotSet => 'inte angivet';

  @override
  String get changeName => 'Ändra';

  @override
  String get cardDetails => 'Detaljer';

  @override
  String get myIdentity => 'Min identitet';

  @override
  String get cardCopyIdentity => 'Kopiera identiteten';

  @override
  String get cardIdentityCopied => 'Identiteten kopierad';

  @override
  String get cardHomeAddress => 'Hemadress';

  @override
  String get cardCopyAddress => 'Kopiera adressen';

  @override
  String get cardAddressCopied => 'Adressen kopierad';

  @override
  String get cardNodeNow => 'Noden jag använder nu';

  @override
  String get cardNodeLast => 'Noden jag använde senast';

  @override
  String get cardCopyNode => 'Kopiera noden';

  @override
  String get cardNodeCopied => 'Noden kopierad';

  @override
  String get cardCopyCard => 'Kopiera kortet';

  @override
  String get cardCardCopied => 'Kortet kopierat';

  @override
  String get cardNameFirst =>
      'Ange ditt namn först: den som skannar ditt kort behöver veta det.';

  @override
  String get cardSetName => 'Ange mitt namn';

  @override
  String get cardTemporaryHow =>
      'Tillfälligt kort: utan hemnod pekar det på noden du använder nu. Välj ett hem i Inställningar.';

  @override
  String get cardTemporaryLast =>
      'Tillfälligt kort: utan hemnod pekar det på noden du använde senast. Välj ett hem i Inställningar.';

  @override
  String get cardTemporaryNone =>
      'Tillfälligt kort: utan hemnod och utan någon nod använd än pekar det inte på någon. Välj ett hem i Inställningar.';

  @override
  String get cardHomeHow => 'Det innehåller adressen till din hemnod.';

  @override
  String get cardTemporary => 'Tillfälligt kort';

  @override
  String get cardTemporaryMark => 'TILLFÄLLIGT';

  @override
  String get cardNot => 'Inte ett kort';

  @override
  String get cardNewer =>
      'Kortet kommer från en nyare bark. Uppdatera appen för att lägga till det.';

  @override
  String get cardNameTooLong => 'Namnet är för långt';

  @override
  String get scanTitle => 'Skanna ett kort';

  @override
  String get scanNoCamera =>
      'Appen får inte använda kameran. Tillåt det i telefonens inställningar eller klistra in kortet.';

  @override
  String get scanPoint => 'Rikta kameran mot kortet på den andra telefonen';

  @override
  String get factRole =>
      'Ett relä har oftast extern ström, till exempel USB, och lyssnar hela tiden och skickar vidare meddelanden åt noderna runt omkring. En sömnig nod går på batteri: den vaknar bara korta stunder och skickar och tar emot via ett relä i närheten, sitt ankare. Om du håller in nodens knapp byter den roll tills strömförsörjningen ändras nästa gång.';

  @override
  String get factMoving =>
      'Noden avgör det själv med sin GPS: efter drygt en minut på andra positioner än där den stod räknas den som en nod som bärs omkring, och efter fyra timmar på samma ställe räknas den som stillastående igen. Platsen för en nod som bärs omkring tas från dess GPS, och den tar inte emot ny post åt andra, eftersom den snart kan vara borta. Om du anger platsen i appens Inställningar räknas noden som stillastående direkt.';

  @override
  String get factAnchor =>
      'En sömnig nod skickar och tar emot via ett relä i närheten, sitt ankare: ankaret sparar dess post och lämnar över den varje gång noden vaknar, och den sömniga nodens adress är ankarets plats. Utan ankare sparar och skickar den vidare meddelanden själv.';

  @override
  String get factPlace =>
      'Meddelanden hittar en nod via dess adress: en position och nodens ID. Ett reläs position är dess plats, från dess GPS om ingen har angett en i appens Inställningar, som i så fall gäller; inget meddelande når ett relä som ännu saknar plats. En sömnig nod med ankare nås på ankarets plats och behöver ingen egen GPS-position.';

  @override
  String get factPower =>
      'USB betyder extern ström, och med den kan en nod vara relä hela tiden. På batteri räknas värdet ut från cellens spänning, så det är ungefärligt; i den här nodens egen vy visas den råa avläsningen i millivolt. När ungefär en femtedel är kvar räknas batteriet som lågt, och ett relä på batteri blir då sömnigt för att spara resten.';

  @override
  String factLink(String fair, String good) {
    return 'Hur bra den här noden hör den andra: hur högt dess signal ligger över radiobruset här. Under $fair dB går ett helt meddelande ofta förlorat när signalen sviktar, så länken är svag och används bara när ingen annan finns kvar; från $good dB är den bra; däremellan medelgod. Den mäts åt ett håll: den andra noden kan höra den här bättre eller sämre.';
  }

  @override
  String get factLastHeard =>
      'Varje nod skickar då och då ett kort hjärtslag som säger vem och var den är; den här noden hör varje grannes med några minuters mellanrum. En granne som inte hörts på flera minuter försvinner från listan.';

  @override
  String get factDistance =>
      'Den raka linjen från den här nodens plats till den andras, uträknad av appen från de två positionerna, så den visas bara när båda har en plats. Hur långt radio når beror på höjd och på vad som står emellan: reläer på hustak hör varandra på ungefär 3 km.';

  @override
  String get factKnown =>
      'Hur många noder den här noden hör, enligt den själv. En som den hör väl hör troligen den också; en som har tagit emot ett meddelande från den gör det säkert.';

  @override
  String factGpsSignal(int floor) {
    return 'Hur starkt nodens GPS hör satelliterna, i dB-Hz, vid den senaste avläsningen, och hur länge sedan den var: en nod som står still låter sin GPS vila, så avläsningen kan vara gammal. Under $floor tar noden ingen position från den; fri himmel ger ungefär 40. Flytta noden till en plats där värdet är högre, eller ange platsen för hand.';
  }

  @override
  String get factVersion =>
      'Versionen av programvaran som noden kör. En ny version sprids av sig själv: en nod som får den, från en telefon eller via USB, skickar den till reläerna runt omkring en bit i taget och lämnar kanalerna åt meddelandena. En nod tar bara emot en nyare version som projektet har signerat, och medan den hämtar en visar den här raden vilken version och hur många block den har fått.';

  @override
  String get factExchanged =>
      'Den här noden har lämnat ett meddelande till den, och den tog emot det. Det bevisar att länken fungerar åt båda hållen: den hör den här noden, och hörs själv.';

  @override
  String get factSkipped =>
      'Den har inte svarat den här noden på sistone, eller har bett den vänta. Meddelanden tar en annan väg där de kan, och den provas igen senare.';

  @override
  String get factPaired =>
      'Den här telefonen är parkopplad med den här noden: noden skickar ut dina meddelanden i nätet och sparar dem som är till dig tills appen läser dem. Bara den parkopplade telefonen ser nodens grannar på den här kartan.';

  @override
  String get factRoleLabel => 'Roll';

  @override
  String get factMovingLabel => 'Rörelse';

  @override
  String get factAnchorLabel => 'Ankare';

  @override
  String get factPlaceLabel => 'Plats';

  @override
  String get factPowerLabel => 'Ström';

  @override
  String get factLinkLabel => 'Länk';

  @override
  String get factLastHeardLabel => 'Senast hörd';

  @override
  String get factDistanceLabel => 'Avstånd';

  @override
  String get factKnownLabel => 'Grannar';

  @override
  String get gpsSignal => 'GPS-signal';

  @override
  String get factVersionLabel => 'Version';

  @override
  String get factExchangedLabel => 'Åt båda hållen';

  @override
  String get factSkippedLabel => 'Hoppas över tills vidare';

  @override
  String get factPairedLabel => 'Parkopplad';

  @override
  String get factRoleSleepyName => 'roll, sömnig';

  @override
  String get factRoleRelayName => 'roll, relä';

  @override
  String get factMovingName => 'rörelse';

  @override
  String get factAnchorName => 'ankare';

  @override
  String get factPlaceName => 'plats';

  @override
  String get factPlaceByPersonName => 'plats, angiven för hand';

  @override
  String get factPlaceFromGpsName => 'plats, från GPS';

  @override
  String get factPlaceAnchorsName => 'plats, ankarets';

  @override
  String get factPowerName => 'ström';

  @override
  String get factBatteryName => 'batteri';

  @override
  String get factLinkGoodName => 'länk, bra';

  @override
  String get factLinkFairName => 'länk, medelgod';

  @override
  String get factLinkWeakName => 'länk, svag';

  @override
  String get factLastHeardName => 'senast hörd';

  @override
  String get factDistanceName => 'avstånd';

  @override
  String get factKnownName => 'grannar';

  @override
  String get factVersionName => 'programvaruversion';

  @override
  String get factPairedName => 'parkopplad';

  @override
  String get factExchangedName => 'hörs åt båda hållen';

  @override
  String get factSkippedName => 'hoppas över tills vidare';

  @override
  String get factRoleSleepy =>
      'sömnig: vaknar korta stunder, kommunicerar via sitt ankare';

  @override
  String get factRoleRelay => 'relä: skickar vidare andras meddelanden';

  @override
  String get factCarried => 'bärs omkring';

  @override
  String get factFixed => 'står still';

  @override
  String get factAnchored => 'förankrad';

  @override
  String factAnchoredTo(String node) {
    return 'förankrad vid $node';
  }

  @override
  String get factNoAnchor => 'inget ankare än';

  @override
  String get factThisNodesAnchor => 'den här nodens ankare';

  @override
  String get factNoPlace => 'ingen plats än';

  @override
  String get factPlaceUnknown => 'inte känd än';

  @override
  String factPlaceByPerson(String place) {
    return 'angiven för hand\n$place';
  }

  @override
  String factPlaceFromGps(String place) {
    return 'från GPS\n$place';
  }

  @override
  String factPlaceAnchors(String place) {
    return 'ankarets\n$place';
  }

  @override
  String get factBatteryLow => 'lågt batteri';

  @override
  String get notRead => 'inte avläst';

  @override
  String factPercent(int percent) {
    return '$percent %';
  }

  @override
  String millivolts(int voltage) {
    return '$voltage mV';
  }

  @override
  String get noReading => 'ingen avläsning';

  @override
  String factGpsTooWeak(int signal) {
    return '$signal dB-Hz · för svag för en position';
  }

  @override
  String factGpsEnough(int signal) {
    return '$signal dB-Hz · räcker för en position';
  }

  @override
  String get factGpsNoSatellites => 'inga satelliter';

  @override
  String factGpsAgo(String reading, String ago) {
    return '$reading, $ago';
  }

  @override
  String get factLinkGood => 'bra';

  @override
  String get factLinkFair => 'medelgod';

  @override
  String get factLinkWeak => 'svag';

  @override
  String factLinkReading(String rssi, String quality) {
    return '$rssi dBm · $quality';
  }

  @override
  String factLinkDetail(String margin) {
    return 'Den här länken: $margin dB över radiobruset.';
  }

  @override
  String timeSecondsAgo(int seconds) {
    return 'för $seconds s sedan';
  }

  @override
  String factMetres(int metres) {
    return '$metres m';
  }

  @override
  String factKilometres(String kilometres) {
    return '$kilometres km';
  }

  @override
  String factKnownValue(int heard) {
    return 'hör $heard';
  }

  @override
  String factKnownDetail(int heard, int strong, int exchanged) {
    return 'Av de $heard den hör hörs $strong väl, och $exchanged har tagit emot ett meddelande från den.';
  }

  @override
  String factVersionGetting(
    String version,
    String gathers,
    int complete,
    int blocks,
  ) {
    return '$version · hämtar $gathers $complete/$blocks';
  }

  @override
  String get factExchangedValue =>
      'den tog emot ett meddelande från den här noden';

  @override
  String get factSkippedValue => 'provas igen senare';

  @override
  String get factPairedWithThis => 'med den här telefonen';

  @override
  String get mapShowMe => 'Visa var jag är';

  @override
  String get mapLookNearby => 'Leta efter noder i närheten';

  @override
  String get mapLooking => 'Letar efter noder i närheten…';

  @override
  String get mapNoAirtime =>
      'Noden måste vänta innan den sänder. Försök igen snart.';

  @override
  String get mapCannotLook =>
      'Noden kan inte leta just nu. Försök igen senare.';

  @override
  String get mapNoPlaceNoBurst =>
      'Noden har ingen plats än, så den frågar bara noderna den redan hör.';

  @override
  String get mapNotConnected =>
      'Inte ansluten till en nod: anslut för att se dess grannar.';

  @override
  String get mapGuest =>
      'Ansluten som gäst: bara telefonen som är parkopplad med noden ser dess grannar.';

  @override
  String mapReadFailed(String error) {
    return 'Det gick inte att läsa grannarna: $error';
  }

  @override
  String get mapNothing =>
      'Noden har ingen plats än och har inte hört någon granne: det finns inget att visa.';

  @override
  String get nodeNeedsUpdate => 'Noden behöver uppdateras.';

  @override
  String get neighbourNeedsUpdate => 'Den här grannen behöver uppdateras.';

  @override
  String get neighboursNeedUpdate => 'Grannarna behöver uppdateras.';

  @override
  String get sentNodeNeedsUpdate =>
      'noden behöver uppdateras, skickas när den kan';

  @override
  String get sentNeighboursNeedUpdate =>
      'grannarna behöver uppdateras, skickas när de kan';

  @override
  String get sentAgainWhenItCan =>
      'Appen skickar det igen av sig själv så fort noden kan.';

  @override
  String get mapNeighboursListed =>
      'Noden vet inte var den är än, så dess grannar listas här i stället för att ritas ut.';

  @override
  String get mapAttribution => '© OpenStreetMap-bidragsgivare';

  @override
  String get mapNoPlaceNoLines =>
      'Noden har ingen egen plats. Tryck på nålen ovan för att visa den där din telefon är.';

  @override
  String get mapNoPlaceAtYou => 'Noden visas där din telefon är.';

  @override
  String mapNeighboursUnknown(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other:
          '$count grannar ritas vid den här noden tills noden själv vet var den är',
      one:
          '$count granne ritas vid den här noden tills noden själv vet var den är',
    );
    return '$_temp0';
  }

  @override
  String get mapNoTiles =>
      'Ingen karta: inget internet, och området är inte sparat.';

  @override
  String mapLastReadFailed(String error) {
    return 'Den senaste läsningen misslyckades: $error';
  }

  @override
  String get mapKindSleepy => 'sömnig';

  @override
  String get mapKindRelay => 'relä';

  @override
  String get mapThisNode => 'den här noden';

  @override
  String get mapAsking => 'Frågar den om ström, grannar och version…';

  @override
  String get mapNoAnswerSleepy =>
      'Den svarade inte: den sover mellan sina vakna stunder.';

  @override
  String get mapNoAnswer => 'Den svarade inte.';

  @override
  String get mapNoLongerHeard => 'Inte längre bland den här nodens grannar.';

  @override
  String mapNodesHere(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count noder här',
      one: '$count nod här',
    );
    return '$_temp0';
  }

  @override
  String mapNodesHereNamed(int count, String names) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count noder här: $names',
      one: '$count nod här: $names',
    );
    return '$_temp0';
  }

  @override
  String mapNeighboursRead(int count, String time) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count grannar, lästa $time',
      one: '$count granne, läst $time',
    );
    return '$_temp0';
  }

  @override
  String get mapLegend => 'Teckenförklaring';

  @override
  String get mapBandGood => 'bra länk';

  @override
  String get mapBandFair => 'medelgod länk';

  @override
  String get mapBandWeak => 'svag länk';

  @override
  String get mapLegendRelay => 'ett relä';

  @override
  String get mapLegendSleepy => 'en sömnig nod';

  @override
  String get mapLegendCarried => 'en nod som bärs omkring';

  @override
  String get mapLegendShared => 'noder på samma plats';

  @override
  String get mapLegendSkipped => 'hoppas över tills vidare';

  @override
  String get mapLegendYou =>
      'du: din position stannar på telefonen och skickas eller sparas aldrig';

  @override
  String mapHomeOf(String names) {
    return 'Hem: $names';
  }

  @override
  String get mapYou => 'du';

  @override
  String mapLastSeen(String names) {
    return 'Sågs senast: $names';
  }

  @override
  String mapSeenAgo(String name, String ago) {
    return '$name $ago';
  }

  @override
  String get ok => 'OK';

  @override
  String get debug => 'Felsökning';

  @override
  String get debugMe => 'Jag';

  @override
  String get debugBench => 'Testbänk';

  @override
  String get debugStatus => 'Status';

  @override
  String get debugGivenBackHeading => 'Återlämnat';

  @override
  String get debugConnectPaired =>
      'Anslut en parkopplad nod för att välja en programvarufil.';

  @override
  String get debugPickFirmware => 'Välj en programvarufil';

  @override
  String get debugValue => 'Värde';

  @override
  String get debugEmpty => 'tomt';

  @override
  String debugGivenBack(String id, String why, int wait) {
    return '$id, $why, vänta $wait s';
  }

  @override
  String get debugSent => 'Skickade';

  @override
  String get debugReceived => 'Mottagna';

  @override
  String get debugLog => 'Logg';

  @override
  String get debugNone => 'Inga';

  @override
  String get debugNothingYet => 'Inget än';

  @override
  String get debugIdentity => 'Identitet';

  @override
  String get debugNoValue => 'ingen';

  @override
  String get debugUnsentAtHome => 'Brevlåda: kvar på hemnoden';

  @override
  String get debugFetchRounds => 'Hämtningar';

  @override
  String get debugLastSent => 'Senast skickade';

  @override
  String get debugAppVersion => 'Appversion';

  @override
  String get debugDevBuild => 'utvecklingsversion';

  @override
  String get debugLatestRelease => 'Senaste utgåvan';

  @override
  String get debugNotKnown => 'okänd';

  @override
  String debugRelease(int release, int app, int firmware, String checked) {
    return '$release, app $app, programvara $firmware, kontrollerad $checked';
  }

  @override
  String get debugName => 'Namn';

  @override
  String get debugNodeId => 'Nod-ID';

  @override
  String get debugLink => 'Anslutning';

  @override
  String get debugLinkGuest => 'en gästs';

  @override
  String get debugLinkPaired => 'den parkopplade telefonens';

  @override
  String get debugLinkVersion => 'Anslutningens version';

  @override
  String get debugFirmwareImage => 'Programvara';

  @override
  String get debugClock => 'Klocka';

  @override
  String get debugPublic => 'Publik';

  @override
  String get debugYes => 'ja';

  @override
  String get debugNo => 'nej';

  @override
  String get debugPublicGuest => 'ja: en gäst hittade den';

  @override
  String get debugHome => 'Hem';

  @override
  String get debugAddress => 'Adress';

  @override
  String get debugNoAddress => 'ingen än';

  @override
  String get debugAddressCopied => 'Adressen kopierad';

  @override
  String get debugStatusNotRead => 'Inte avläst';

  @override
  String get debugReady => 'Redo att ta emot ett meddelande';

  @override
  String get debugExternalPower => 'Extern ström';

  @override
  String get debugSleepy => 'Sömnig';

  @override
  String get debugCarried => 'Bärs omkring';

  @override
  String get debugMapPoint => 'Position angiven för hand';

  @override
  String get debugAnchorless => 'Utan ankare';

  @override
  String get debugFirstRotation => 'Första rotationen';

  @override
  String debugRotationRunning(String left) {
    return 'pågår, $left kvar';
  }

  @override
  String get debugRotationOver => 'klar';

  @override
  String get debugRelaysKnown => 'Kända reläer';

  @override
  String get debugNeighboursHeard => 'Hörda grannar';

  @override
  String get debugAddressPosition => 'Adressens position';

  @override
  String get debugBattery => 'Batteri';

  @override
  String get debugBatteryNone => 'inte avläst eller på USB';

  @override
  String get debugInbox => 'Meddelanden i inkorgen';

  @override
  String dbHz(int signal) {
    return '$signal dB-Hz';
  }

  @override
  String get pairAgain => 'Parkoppla igen';

  @override
  String get staysYourHome => 'Noden är fortfarande ditt hem.';

  @override
  String get forgetInBluetoothToo =>
      'Glöm noden i Bluetooth-inställningarna också: telefonen har kvar sin parkoppling.';

  @override
  String get settingsBackupAnnounce => 'Reservord: skriv ner dina 12 ord';

  @override
  String get settingsPlaceHere => 'Använd telefonens plats';

  @override
  String get settingsDegreesPlease => 'Ange latitud och longitud i grader';

  @override
  String get settingsNameHow => 'På ditt kort, så att andra ser det';

  @override
  String get settingsDebugHow => 'Vad anslutningen säger, för en felrapport';

  @override
  String get settingsThisNode => 'Den här noden';

  @override
  String get settingsPublic => 'Publik';

  @override
  String get settingsPublicHow =>
      'Alla telefoner i närheten kan skicka meddelanden via den';

  @override
  String settingsPublicFailed(String error) {
    return 'Det gick inte att ändra Publik: $error';
  }

  @override
  String get settingsUnpair => 'Ta bort parkoppling';

  @override
  String settingsUnpairTitle(String node) {
    return 'Ta bort parkopplingen med $node?';
  }

  @override
  String get settingsUnpairHow =>
      'Noden och den här telefonen glömmer varandra; meddelanden och kontakter finns kvar.';

  @override
  String get settingsUnpairLast =>
      'När ingen telefon är kvar blir noden publik.';

  @override
  String get settingsUnpairOthers =>
      'Telefonen är fortfarande parkopplad med dina andra noder.';

  @override
  String get settingsUnpaired => 'Parkopplingen borttagen.';

  @override
  String get settingsUnpairedPublic =>
      'Parkopplingen borttagen. Noden är publik.';

  @override
  String settingsUnpairFailed(String error) {
    return 'Det gick inte att ta bort parkopplingen: $error';
  }

  @override
  String get settingsPhonesPaired => 'Telefoner parkopplade med den här noden';

  @override
  String get settingsPhonesHelp =>
      'Upp till åtta telefoner kan parkoppla med koden på nodens skärm, och var och en kan ändra nodens inställningar: ta bort en telefon du inte känner igen. Ägaren, från början den som först gjorde noden till sitt hem, bestämmer vem mer som har hem här, även på avstånd.';

  @override
  String get settingsPhonesFull =>
      'Full: ta bort en innan en annan kan parkoppla.';

  @override
  String get settingsPhonesHome => 'Telefoner med hem här';

  @override
  String get settingsNoOwner => 'Den här noden har ingen ägare';

  @override
  String get settingsBecomeOwner => 'Bli ägare';

  @override
  String get settingsBattery => 'Batteri';

  @override
  String get settingsBatteryExempt => 'bark får köras med skärmen av.';

  @override
  String get settingsBatteryNotExempt =>
      'Med skärmen av kan Android stänga appens anslutning efter några timmar.';

  @override
  String get settingsLetRun => 'Låt bark köras';

  @override
  String get settingsBackup => 'Reservord';

  @override
  String get settingsBackedUp =>
      'Med dina 12 ord får du tillbaka din identitet på en annan telefon.';

  @override
  String get settingsNotBackedUp =>
      'Skriv ner dina 12 ord: tappar du telefonen utan dem förlorar du din identitet.';

  @override
  String get settingsShowWords => 'Visa mina ord';

  @override
  String get settingsRestore => 'Återställ från ord';

  @override
  String get settingsMyWords => 'Mina 12 ord';

  @override
  String get settingsWroteThem => 'Jag har skrivit ner dem';

  @override
  String get settingsRestoreTitle => 'Återställa från ord?';

  @override
  String get settingsRestoreHow =>
      'Telefonen får den identitet som orden ger. Dina kontakter når dig först när de har fått det nya kortet.';

  @override
  String get restore => 'Återställ';

  @override
  String get settingsYourWords => 'Dina 12 ord';

  @override
  String get settingsNotWords => 'Det är inte 12 reservord';

  @override
  String get restoredIdentity => 'Identiteten återställd';

  @override
  String get settingsPlace => 'Plats';

  @override
  String get settingsNoPlace => 'Noden har ingen plats än.';

  @override
  String settingsPlaceByPerson(String address) {
    return 'Angiven för hand: $address.';
  }

  @override
  String settingsPlaceByGps(String address) {
    return 'Från nodens GPS: $address.';
  }

  @override
  String settingsPlaceAnchors(String address) {
    return 'Ankarets plats: $address.';
  }

  @override
  String get settingsPlaceHow =>
      'För en nod inomhus, utom räckhåll för GPS. Platsen gäller i stället för GPS tills du rensar den.';

  @override
  String get settingsLatitude => 'Latitud';

  @override
  String get settingsLongitude => 'Longitud';

  @override
  String get settingsPlaceSetButton => 'Ange';

  @override
  String get settingsPlaceClear => 'Rensa';

  @override
  String get settingsNotifications => 'Aviseringar';

  @override
  String get settingsNotificationsWhy =>
      'bark säger till när ett meddelande kommer. Android frågar strax om lov.';

  @override
  String settingsPairingFailed(String error) {
    return 'Parkopplingen misslyckades: $error';
  }

  @override
  String settingsConnectingFailed(String error) {
    return 'Anslutningen misslyckades: $error';
  }

  @override
  String get settingsNotPaired => 'Inte parkopplad';

  @override
  String get settingsNotOurs => 'Den här noden är inte längre din';

  @override
  String settingsNotOursHow(String node) {
    return '$node känner inte längre igen den här telefonen. Parkoppla igen med koden på nodens skärm.';
  }

  @override
  String get nodeConnecting => 'Ansluter…';

  @override
  String get settingsStillBusy => 'Upptagen med förra trycket. Vänta lite.';

  @override
  String get nodeTypeCode => 'Skriv koden från nodens skärm';

  @override
  String get nodePairedConnecting => 'Parkopplad, ansluter…';

  @override
  String get node => 'Nod';

  @override
  String get nodeDisconnect => 'Koppla från';

  @override
  String get nodeStopLooking => 'Sluta leta';

  @override
  String get nodeScan => 'Sök';

  @override
  String get nodeStopScan => 'Stoppa';

  @override
  String nodeScanFailed(String error) {
    return 'Sökningen misslyckades: $error';
  }

  @override
  String get nodeNoneFound => 'Ingen nod hittades i närheten.';

  @override
  String get nodeNoneFoundHow => 'Slå på en eller gå närmare.';

  @override
  String get nodePairedWith => 'Parkopplad med';

  @override
  String get nodeForget => 'Glöm';

  @override
  String nodeLostTitle(String node) {
    return '$node känner inte igen den här telefonen';
  }

  @override
  String get nodeLostHelp =>
      'Någon som är parkopplad med noden har tagit bort den här telefonen, noden har tappat sitt minne, eller så har du flyttat hit från en annan telefon. Parkoppla igen parkopplar på nytt med koden på nodens skärm medan noden är inom räckhåll; Glöm tar bort noden från listan här.';

  @override
  String get nodeConnected => 'Ansluten';

  @override
  String get nodeHomeConnected => 'Ditt hem, ansluten';

  @override
  String get nodeLost => 'Känner inte igen den här telefonen';

  @override
  String get nodeHomeLost => 'Ditt hem, känner inte igen den här telefonen';

  @override
  String get nodeUnserved => 'Kan inte användas än. Tryck för att försöka igen';

  @override
  String get nodeHomeUnserved =>
      'Ditt hem, kan inte användas än. Tryck för att försöka igen';

  @override
  String get nodeAway => 'Inte inom räckhåll';

  @override
  String get nodeHomeAway => 'Ditt hem, inte inom räckhåll';

  @override
  String get nodeWeak => 'För svag signal här';

  @override
  String get nodeHomeWeak => 'Ditt hem, för svag signal här';

  @override
  String get nodeNotLooking => 'Letar inte. Tryck för att ansluta';

  @override
  String get nodeHomeNotLooking =>
      'Ditt hem, letar inte. Tryck för att ansluta';

  @override
  String get nodeYourHome => 'Ditt hem';

  @override
  String get nodeFoundPublic => 'publik';

  @override
  String get nodeFoundUnserved => 'kan inte användas än';

  @override
  String get nodePair => 'Parkoppla';

  @override
  String nodePairTitle(String node) {
    return 'Parkoppla med $node?';
  }

  @override
  String get nodePairHow =>
      'Sedan kan du ändra nodens inställningar och uppdatera den. Skriv koden från nodens skärm.';

  @override
  String nodeForgetTitle(String node) {
    return 'Glömma $node?';
  }

  @override
  String get nodeForgetHow => 'Telefonen slutar visa den.';

  @override
  String get nodeForgotten => 'Glömd.';

  @override
  String get nodeForgetLater =>
      'Telefonen tar bort sin parkoppling nästa gång den hör noden, eller så kan du glömma den i Bluetooth-inställningarna nu.';

  @override
  String nodeForgetFailed(String error) {
    return 'Det gick inte att glömma noden: $error';
  }

  @override
  String get peopleMakeOwner => 'Gör till ägare';

  @override
  String get peopleThisPhone => 'den här telefonen';

  @override
  String get peopleYou => 'du';

  @override
  String get peopleOwner => 'ägare';

  @override
  String get peoplePairedToo => 'även parkopplad';

  @override
  String get peopleHomeToo => 'har även hem här';

  @override
  String get peopleLinked => 'ansluten nu';

  @override
  String peopleSeen(String when) {
    return 'sågs $when';
  }

  @override
  String get peopleNeverSeen => 'aldrig sedd';

  @override
  String get peopleChoices => 'Alternativ';

  @override
  String get peopleNoName => 'En telefon utan namn';

  @override
  String peopleRemovePhoneAndHome(String name) {
    return 'Ta bort telefonen som tillhör $name och dess hem?';
  }

  @override
  String get peopleRemoveUnnamedAndHome =>
      'Ta bort telefonen utan namn och dess hem?';

  @override
  String peopleRemovePhone(String name) {
    return 'Ta bort telefonen som tillhör $name?';
  }

  @override
  String get peopleRemoveUnnamed => 'Ta bort telefonen utan namn?';

  @override
  String get peopleRemoveThisHome => 'Ta bort det här hemmet?';

  @override
  String peoplePhoneGoes(String name) {
    return 'Telefonen som tillhör $name kan inte längre använda noden om den inte parkopplas igen.';
  }

  @override
  String get peopleUnnamedGoes =>
      'Telefonen utan namn kan inte längre använda noden om den inte parkopplas igen.';

  @override
  String get peopleNodeStopsMail => 'Noden slutar spara personens post.';

  @override
  String peopleRemoveHome(String name) {
    return 'Ta bort hemmet för $name?';
  }

  @override
  String get peopleRemoveTheirHome => 'Ta bort den här personens hem?';

  @override
  String get peopleHomeStopsMail => 'Ditt hem slutar spara personens post.';

  @override
  String peopleMakeOwnerTitle(String name) {
    return 'Göra $name till ägare?';
  }

  @override
  String get peopleMakeThemOwner => 'Göra den här personen till ägare?';

  @override
  String get peopleOwnerChooses => 'Ägaren väljer vem som har hem här.';

  @override
  String get peopleOwnerChoosesNotYou =>
      'Ägaren väljer vem som har hem här. Det kan du inte längre.';

  @override
  String get peopleTypeCodeNext => 'Sedan skriver du koden som noden visar.';

  @override
  String get peopleShowCode => 'Visa koden';

  @override
  String get peopleGone => 'Redan borta.';

  @override
  String peopleCodeFailed(String error) {
    return 'Det gick inte att be noden om en kod: $error';
  }

  @override
  String get peopleRemoved => 'Borttagen';

  @override
  String peopleIsOwner(String name) {
    return '$name är nu ägare';
  }

  @override
  String get peopleThemOwner => 'Den här personen är nu ägare';

  @override
  String get peopleNotChanged => 'Inget ändrades';

  @override
  String get peopleNotRemoved => 'Inget togs bort';

  @override
  String get peopleWrongCode =>
      'Fel kod, eller för sent. Varje kod fungerar en gång.';

  @override
  String get peopleNewCode => 'Ny kod';

  @override
  String peopleItFailed(String error) {
    return 'Det misslyckades: $error';
  }

  @override
  String get peopleCodeTitle => 'Koden på noden';

  @override
  String peopleCodeHow(String word) {
    return 'Skriv de sex siffrorna under $word på nodens skärm inom 30 s.';
  }

  @override
  String get peopleCode => 'Kod';

  @override
  String linkNeedsFirmware(String node) {
    return '$node behöver nyare programvara. Uppdatera noden.';
  }

  @override
  String linkNeedsApp(String node) {
    return '$node behöver en nyare app. Uppdatera appen.';
  }

  @override
  String get linkMalformed =>
      'appen och noden förstår inte varandra; uppdatera båda';

  @override
  String get linkRefusedHeader =>
      'filen är inte programvara som noden kan läsa';

  @override
  String get linkRefusedVersion =>
      'programvaran är inte nyare än versionen som noden kör';

  @override
  String get linkRefusedBusy =>
      'noden har redan ny programvara som väntar: starta om den först';

  @override
  String get linkRefusedIncomplete =>
      'noden har inte fått alla byte av programvaran';

  @override
  String get linkRefusedHash =>
      'bytena som noden har stämmer inte med programvaran; skicka den igen';

  @override
  String get linkRefusedBattery =>
      'noden har lågt batteri; den sparar programvaran och fortsätter när den är på USB eller laddad';

  @override
  String get linkRefusedFlash => 'fel i nodens flashminne';

  @override
  String get linkRefusedSignature =>
      'programvaran är inte signerad för den här noden; använd programvaran från en utgåva';

  @override
  String get linkAttError => 'noden tog inte emot det; försök igen';

  @override
  String linkNotOurs(String node) {
    return '$node känner inte längre igen den här telefonen';
  }

  @override
  String linkBondKept(String node) {
    return 'Telefonen behöll sin gamla parkoppling med $node, så den kan inte använda noden. Glöm den i Bluetooth-inställningarna.';
  }

  @override
  String linkEnded(String node) {
    return 'Anslutningen till $node bröts. Försök igen närmare den';
  }

  @override
  String linkNotPaired(String full) {
    return 'Inte parkopplad: avbruten, fel kod eller så är noden full (skärmen visar $full)';
  }

  @override
  String linkNotSeen(String node) {
    return '$node hittades inte: gå närmare och försök igen';
  }

  @override
  String get linkImageTooShort => 'filen är för kort';

  @override
  String get linkImageNotOne => 'filen är ingen programvara för en nod';

  @override
  String get linkImageFormat => 'filen har ett okänt format';

  @override
  String get linkImageLength => 'filens längd stämmer inte';

  @override
  String get linkImageHash => 'filens kontrollsumma stämmer inte';

  @override
  String get fullNode =>
      'Den här noden är full: åtta telefoner är parkopplade med den.';

  @override
  String get homeNone => 'Ingen: ditt kort är tillfälligt.';

  @override
  String homeAt(String node) {
    return 'Noden $node.';
  }

  @override
  String get homeNoPlace =>
      'Den här noden har ingen plats än, så den kan inte bli ett hem.';

  @override
  String get homeNoPlaceSetIt =>
      'Den här noden har ingen plats än, så den kan inte bli ett hem. Ange platsen under Den här noden.';

  @override
  String get homeNeedsPower =>
      'Ett hem måste ha ström hela tiden och stå på ett ställe.';

  @override
  String get homeNeedsFlash => 'Ett hem behöver en minneskrets som fungerar.';

  @override
  String get homeKeyGone =>
      'Ditt hem sparar inte längre din post. Gör noden till ditt hem igen eller välj ett annat.';

  @override
  String get homeSilent => 'Ditt hem har inte svarat på en halvtimme.';

  @override
  String get homeHoldsOtherKey =>
      'Den här noden sparar post åt den här telefonen men är inte ditt hem.';

  @override
  String get homeOthers => 'Den här noden är någon annans hem.';

  @override
  String get homeRemove => 'Ta bort hemmet';

  @override
  String get homeForgetMe => 'Glöm mig här';

  @override
  String get homeUseExisting => 'Använd mitt befintliga hem';

  @override
  String homeNoAnswer(String node) {
    return '$node svarade inte. Inget ändrades.';
  }

  @override
  String homeNoPath(String node) {
    return 'Ingen väg hittades till $node. Inget ändrades.';
  }

  @override
  String get mailboxFetchNoPath => 'Ingen väg hittades till ditt hem';

  @override
  String homeAsking(String node) {
    return 'Frågar $node efter din post…';
  }

  @override
  String homeAskWaits(String node) {
    return 'Väntar på en nod för att fråga $node efter din post';
  }

  @override
  String get homeCommandWaits =>
      'Din begäran väntar på en nod och går sedan till ditt hem';

  @override
  String homeLeaving(String node) {
    return 'Lämnar $node: noden skickar dig din post och glömmer sedan bort dig.';
  }

  @override
  String get homePeople => 'Personer med hem här';

  @override
  String get homeYouOwner => 'Du är ägare till hemmet.';

  @override
  String get homeShowThem => 'Visa listan';

  @override
  String get askAgain => 'Fråga igen';

  @override
  String homeAskFailed(String error) {
    return 'Det gick inte att fråga: $error';
  }

  @override
  String homeSetFailed(String error) {
    return 'Det gick inte att ändra hemmet: $error';
  }

  @override
  String get homeRemoveTitle => 'Ta bort hemmet?';

  @override
  String get homeSetTitle => 'Göra den här noden till hem?';

  @override
  String get homePairFirst =>
      'Först parkopplar du: skriv koden från nodens skärm.';

  @override
  String get homeCardWaits =>
      'Ditt kort ändras inte, men den senaste ändringen väntar fortfarande på Skicka mitt kort.';

  @override
  String get homeCardSame => 'Ditt kort ändras inte.';

  @override
  String get homeCardChanges => 'Ditt kort ändras.';

  @override
  String homeCardGoes(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: 'Ditt nya kort går till dina $count kontakter.',
      one: 'Ditt nya kort går till din kontakt.',
    );
    return '$_temp0';
  }

  @override
  String get homeSet => 'Gör till hem';

  @override
  String get homeHelp =>
      'Ditt hem är en nod som har ström och står på ett ställe: den sparar meddelanden till dig medan du är borta, ditt kort anger dess adress, och din post kommer därifrån av sig själv till noden du använder, ungefär tio minuter efter att du stannat någonstans. Utan hem är ditt kort tillfälligt: det anger noden du använder nu, eller använde senast, som sparar din post bara så länge du kommer tillbaka till den. Efter en återställning från dina 12 ord hittar Använd mitt befintliga hem ditt hem igen via dess adress.';

  @override
  String get homePeopleHelp =>
      'Som ägare väljer du, var du än är, vem som har ett hem här: ge en kontakt ett hem här från menyn i samtalet med kontakten, ta bort en persons hem eller gör någon annan till ägare.\n\nVarje ändring går till ditt hem tillsammans med en fråga efter din post, och svaret kommer tillbaka med posten.';

  @override
  String get homeAddressTitle => 'Adressen till ditt hem';

  @override
  String get homeAddressHow =>
      'De 26 hexadecimala siffrorna i adressen eller ett av dina kort som anger den.';

  @override
  String get homeAddressLabel => 'Adress eller kort';

  @override
  String get homeCardNoHome => 'Det kortet anger inget hem';

  @override
  String get homeNotAddress => 'Varken adress eller kort';

  @override
  String get homeScanCard => 'Skanna ett kort';

  @override
  String get homeAskIt => 'Fråga noden';

  @override
  String get mailboxFetchQueued => 'Väntar på en nod för att fråga ditt hem';

  @override
  String get mailboxAtHome => 'Hemma kommer posten av sig själv';

  @override
  String get mailboxStillWaiting => 'Väntar fortfarande på svar';

  @override
  String get mailboxNoPlace =>
      'Den här noden har ingen plats än, så posten kan inte komma tillbaka hit';

  @override
  String get mailboxFetching => 'Frågar ditt hem efter din post';

  @override
  String get mailboxNotConnected => 'Inte ansluten till en nod';

  @override
  String get mailboxRefused => 'Noden sa nej. Inget ändrades.';

  @override
  String get mailboxIsHome => 'Den här noden är ditt hem';

  @override
  String get mailboxIsHomeLeft =>
      'Den här noden är ditt hem. Ditt gamla hem skickar dig din post och glömmer sedan bort dig.';

  @override
  String get mailboxNoHome => 'Inget hem';

  @override
  String get mailboxRefusedStillHome =>
      'Noden sa nej och är fortfarande ditt hem.';

  @override
  String get mailboxHomeRemoved => 'Hemmet har tagits bort';

  @override
  String get mailboxHomeRemovedLeft =>
      'Hemmet har tagits bort. Ditt gamla hem skickar dig din post och glömmer sedan bort dig.';

  @override
  String get mailboxNoGift => 'Inget hem att använda';

  @override
  String mailboxNodeIsHome(String node) {
    return '$node är ditt hem';
  }

  @override
  String mailboxNodeIsHomeLeft(String node) {
    return '$node är ditt hem. Ditt gamla hem skickar dig din post och glömmer sedan bort dig.';
  }

  @override
  String get mailboxHasHome => 'Du har redan ett hem';

  @override
  String mailboxAsking(String node) {
    return 'Frågar $node efter din post';
  }

  @override
  String mailboxKeepsNot(String node) {
    return '$node sparar inte din post. Inget ändrades.';
  }

  @override
  String get mailboxHomeGone =>
      'Ditt hem sparar inte längre din post. Välj ett nytt hem i Inställningar.';

  @override
  String get mailboxRefusedStillKeeps =>
      'Noden sa nej och sparar fortfarande din post.';

  @override
  String get mailboxForgotYou => 'Noden glömde bort dig';

  @override
  String get mailboxNotPaired => 'Inte parkopplad, så noden blev inte ditt hem';

  @override
  String get mailboxNeedsPower =>
      'Parkopplad, men ett hem måste ha ström hela tiden och stå på ett ställe';

  @override
  String get mailboxNoHomeNode => 'Ingen hemnod';

  @override
  String get mailboxSentHome =>
      'Skickat till ditt hem; svaret kommer med din post';

  @override
  String get mailboxNotAtHome => 'Inte ansluten till ditt hem';

  @override
  String get mailboxYouOwner => 'Du är nu ägare';

  @override
  String get mailboxNotTaken => 'Noden gjorde dig inte till ägare';

  @override
  String get mailboxOnlyOwner => 'Bara ägaren till ditt hem kan dela det';

  @override
  String get mailboxNotOwner => 'Enligt ditt hem är du inte ägare';

  @override
  String mailboxShared(String name) {
    return '$name har nu ett hem på din hemnod och får besked om det';
  }

  @override
  String get mailboxHomeFull => 'Ditt hem är fullt: det rymmer åtta personer';

  @override
  String get mailboxRemoved => 'Togs bort från ditt hem';

  @override
  String get mailboxNewOwner => 'Ditt hem har en ny ägare';

  @override
  String mailboxIsOwner(String name) {
    return '$name är nu ägare till ditt hem';
  }

  @override
  String get mailboxGone => 'Redan borta';

  @override
  String get placeDenied => 'Appen får inte använda platsen';

  @override
  String get placeNone => 'Kunde inte hitta telefonens plats';

  @override
  String get placeDeniedForever =>
      'bark får inte använda platsen. Tillåt det i telefonens inställningar.';

  @override
  String get placeOpenSettings => 'Inställningar';

  @override
  String version(int version) {
    return 'Version $version';
  }

  @override
  String get sendToNode => 'Skicka till noden';

  @override
  String installInstalling(String node, int version) {
    return '$node installerar version $version och är tillbaka om ungefär en minut';
  }

  @override
  String installInstallingLate(String node, int version) {
    return '$node installerar version $version och är inte tillbaka än';
  }

  @override
  String installSentHelp(String node, int version) {
    return '$node startar om med version $version, som den här telefonen skickade, och är borta ungefär en minut. Telefonen väntar på noden och ansluter igen av sig själv.';
  }

  @override
  String installMeshHelp(String node, int version) {
    return '$node fick version $version från noderna runt omkring. Noden startar snart om, och det tar ungefär en minut. Telefonen ansluter igen av sig själv.';
  }

  @override
  String get updateTitle => 'Uppdatera programvaran';

  @override
  String get updateNotConnected => 'Inte ansluten till en nod.';

  @override
  String updateRuns(String node, int version) {
    return '$node kör version $version.';
  }

  @override
  String updateRunsSince(String node, int version, int from, String ago) {
    return '$node kör version $version, uppdaterad från version $from $ago.';
  }

  @override
  String get updatesInstall => 'Installera';

  @override
  String get debugCopyLog => 'Kopiera loggen';

  @override
  String get debugLogCopied => 'Loggen kopierad';

  @override
  String get updateLatest => 'Ladda ner senaste utgåvan';

  @override
  String get updatePickFile => 'Välj en fil';

  @override
  String get updatePickedFile => 'en vald fil';

  @override
  String get updateNoFile => 'ingen fil vald';

  @override
  String get updateDownloadFailed =>
      'filen kunde inte laddas ner: kontrollera internetanslutningen';

  @override
  String updateNoFirmware(String error) {
    return 'Det gick inte att hämta programvaran: $error';
  }

  @override
  String get updateHearsNoOne => 'Noden hör ingen';

  @override
  String updateHearsNoOneWarning(int version) {
    return 'Sedan version $version hör noden ingen annan nod.';
  }

  @override
  String updateHearsNoOneHelp(String file) {
    return 'Den nya programvaran kan ha slagit ut radion. För att gå tillbaka trycker du två gånger på nodens återställningsknapp och kopierar sedan $file, från utgåvan den körde innan, till noden via USB. Telefonen kan inte skicka en äldre version.';
  }

  @override
  String get updateNoRelease => 'Ingen känd utgåva än.';

  @override
  String updateReleaseNoFirmware(int release) {
    return 'Utgåva $release innehåller ingen programvara för noder.';
  }

  @override
  String updateRunsLatest(int version) {
    return 'Noden kör redan programvaran från den senaste utgåvan, version $version.';
  }

  @override
  String updateRunsNewer(int version) {
    return 'Noden kör en nyare version än programvaran från den senaste utgåvan, $version.';
  }

  @override
  String updateImage(String source, int kib) {
    return '$source, $kib KiB';
  }

  @override
  String updateImageNotNewer(String source, int kib) {
    return '$source, $kib KiB: inte nyare än nodens';
  }

  @override
  String updateOnNode(int held, int total) {
    return '$held av $total KiB på noden';
  }

  @override
  String get updateSending => 'Skickar…';

  @override
  String get updateChecking => 'Noden kontrollerar programvaran…';

  @override
  String get updateGoOn => 'Fortsätt';

  @override
  String get updateTryAgain => 'Försök igen';

  @override
  String updateReboot(int version) {
    return 'Starta om med version $version';
  }

  @override
  String get updateStalled => 'Noden tar inte emot några delar';

  @override
  String get updatePaused =>
      'Anslutningen bröts; uppdateringen fortsätter när noden är tillbaka';

  @override
  String updateHolds(int version) {
    return 'Noden har tagit emot version $version';
  }

  @override
  String get updateDisplaced =>
      'En annan telefon började uppdatera noden, så den här uppdateringen avbröts. Försök igen senare.';

  @override
  String updateChecked(int version) {
    return 'Noden har kontrollerat version $version';
  }

  @override
  String updateCommitFailed(String error) {
    return 'Det gick inte att starta kontrollen av programvaran: $error';
  }

  @override
  String updateStopped(String error) {
    return 'Uppdateringen avbröts: $error';
  }

  @override
  String updateRefused(String reason) {
    return 'Noden sa nej: $reason';
  }

  @override
  String get updateRefusedNoReason => 'Noden sa nej utan att säga varför';

  @override
  String get updateRestarts => 'Noden startar om, det tar ungefär en minut';

  @override
  String get updateNotBack =>
      'Noden är inte tillbaka och kan vara utom räckhåll';

  @override
  String updateRebootFailed(String error) {
    return 'Omstarten misslyckades: $error';
  }

  @override
  String updateOtherNode(String node) {
    return 'ansluten till en annan nod än $node';
  }

  @override
  String get updatePairedOnly =>
      'bara en telefon som är parkopplad med noden kan uppdatera den';

  @override
  String updateDidNotStart(int version, int running) {
    return 'Version $version startade inte; noden är tillbaka på version $running';
  }

  @override
  String get updatesHeading => 'Uppdateringar';

  @override
  String get updatesCheck => 'Sök efter uppdateringar';

  @override
  String get updatesUnreached => 'Det gick inte att nå listan över utgåvor';

  @override
  String get updatesApp => 'App';

  @override
  String get updatesDevBuild => 'En utvecklingsversion';

  @override
  String updatesAppOut(int version, int latest) {
    return 'Version $version; $latest finns nu';
  }

  @override
  String updatesAppDownloading(int version, int latest) {
    return 'Version $version; laddar ner $latest…';
  }

  @override
  String updatesAppDownloadingPercent(int version, int latest, int percent) {
    return 'Version $version; laddar ner $latest… $percent %';
  }

  @override
  String updatesAppReady(int version, int latest) {
    return 'Version $version; $latest är nedladdad';
  }

  @override
  String updatesAppFailed(int version, int latest) {
    return 'Version $version; $latest kunde inte laddas ner';
  }

  @override
  String updatesAppNotStarted(int version, int latest) {
    return 'Version $version; $latest är nedladdad, men installationen öppnades inte';
  }

  @override
  String get updatesNodeNewer => 'Uppdatera appen för nodens nya funktioner';

  @override
  String get updatesNodeFirmware => 'Nodens programvara';

  @override
  String get nodeNotConnected => 'Inte ansluten';

  @override
  String get updatesGuest =>
      'Bara nodens parkopplade telefoner kan uppdatera noden';

  @override
  String updatesFirmwareOut(int version, int latest) {
    return 'Version $version; $latest finns nu';
  }

  @override
  String releaseLine(String app, String node) {
    return '$app; $node';
  }

  @override
  String get releaseAppDev => 'Appen är en utvecklingsversion';

  @override
  String releaseAppOut(int version) {
    return 'Appversion $version finns nu: installera den nedan';
  }

  @override
  String releaseAppUpToDate(int version) {
    return 'Appen är den senaste versionen ($version)';
  }

  @override
  String get releaseNoNode => 'ingen nod ansluten';

  @override
  String get releaseNotYours => 'du kan inte uppdatera noden';

  @override
  String get releaseFirmwareDev =>
      'nodens programvara är en utvecklingsversion';

  @override
  String releaseNoneCarried(int version) {
    return 'noden kör version $version; utgåvan innehåller ingen programvara för noder';
  }

  @override
  String releaseFirmwareOut(int version) {
    return 'nodprogramvara $version finns nu: skicka den nedan';
  }

  @override
  String releaseFirmwareUpToDate(int version) {
    return 'nodens programvara $version är den senaste';
  }

  @override
  String get identityHelp =>
      'Filen innehåller din identitet, ditt namn, ditt hem, dina kontakter och noderna du har parkopplat med, och även dina meddelanden om du kryssar i rutan; ditt lösenord låser den, och utan lösenordet kan ingen öppna filen, inte ens du. På den nya telefonen trycker du på Återställ från en fil och parkopplar sedan med dina noder igen. Använd en telefon i taget: två telefoner med samma identitet skulle var och en ta emot post som den andra aldrig ser.';

  @override
  String get identitySaveHow =>
      'Spara identiteten i en fil för att flytta till en ny telefon.';

  @override
  String get identitySave => 'Spara i en fil';

  @override
  String get identityRestore => 'Återställ från en fil';

  @override
  String get identitySaveTitle => 'Spara min identitet';

  @override
  String get identitySaved => 'Sparat';

  @override
  String get identityNotSaved => 'Inte sparat';

  @override
  String identitySaveFailed(String error) {
    return 'Det gick inte att spara: $error';
  }

  @override
  String identityNoStream(String uri) {
    return 'det gick inte att skriva till $uri';
  }

  @override
  String get identitySaveBusy => 'en sparning pågår redan';

  @override
  String get identityRestoreTitle => 'Återställa från en fil?';

  @override
  String get identityRestoreHow =>
      'Detta ersätter identiteten, kontakterna och meddelandena på den här telefonen.';

  @override
  String get identityChooseFile => 'Välj fil';

  @override
  String identityOpenFailed(String error) {
    return 'Det gick inte att öppna filen: $error';
  }

  @override
  String get identityPasswordTitle => 'Filens lösenord';

  @override
  String get identityRestoredPairAgain =>
      'Identiteten återställd. Parkoppla igen med dina noder.';

  @override
  String identityRefused(String reason) {
    return '$reason Inget ändrades.';
  }

  @override
  String get identityNotFile => 'Det här är ingen identitetsfil från bark.';

  @override
  String get identityOtherLayout =>
      'Filen kommer från en annan version av appen.';

  @override
  String get identityWrongPassword => 'Fel lösenord eller så är filen skadad.';

  @override
  String get identityPassword => 'Lösenord';

  @override
  String get identityPasswordAgain => 'Upprepa lösenordet';

  @override
  String get identityNotSame => 'Lösenorden är olika';

  @override
  String get identityAddMessages => 'Ta med mina meddelanden';

  @override
  String get identityOnePhone => 'Använd identiteten på en telefon i taget.';
}
