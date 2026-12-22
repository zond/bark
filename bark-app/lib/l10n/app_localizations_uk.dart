// ignore: unused_import
import 'package:intl/intl.dart' as intl;

import 'app_localizations.dart';

// ignore_for_file: type=lint

/// The translations for Ukrainian (`uk`).
class AppLocalizationsUk extends AppLocalizations {
  AppLocalizationsUk([String locale = 'uk']) : super(locale);

  @override
  String get contacts => 'Контакти';

  @override
  String get myCard => 'Моя картка';

  @override
  String get archived => 'Архів';

  @override
  String get nearbyNodes => 'Вузли поблизу';

  @override
  String get settings => 'Налаштування';

  @override
  String get manual => 'Посібник';

  @override
  String get usersChannel => 'Канал у Telegram';

  @override
  String get undo => 'Скасувати';

  @override
  String get conversationsNoBrowser => 'Немає браузера, щоб відкрити сторінку';

  @override
  String get conversationsBackupTitle => 'Запишіть свої 12 резервних слів';

  @override
  String get conversationsBackupWhy =>
      'Якщо ви втратите телефон, вони повернуть вашу особу на новому.';

  @override
  String get conversationsNone =>
      'Розмов ще немає. Додайте контакт або покажіть свою картку.';

  @override
  String conversationsArchived(int count) {
    return '$count в архіві';
  }

  @override
  String get conversationsNew => 'Нова розмова';

  @override
  String conversationsWasArchived(String name) {
    return '$name: розмову заархівовано';
  }

  @override
  String conversationsYou(String text, String state) {
    return 'Ви: $text, $state';
  }

  @override
  String get startTitle => 'Початок';

  @override
  String get startDone => 'Зроблено';

  @override
  String get startToDo => 'Зробити';

  @override
  String get startName => 'Ваше ім\'я';

  @override
  String get startNameHow => 'Щоб люди знали, хто ви.';

  @override
  String get startNode => 'Вузол';

  @override
  String get startNodeHow =>
      'Застосунок сам знайде вузол, коли той буде поруч.';

  @override
  String get startContact => 'Ваш перший контакт';

  @override
  String get startContactHow => 'Відскануйте картку людини або покажіть свою.';

  @override
  String get startHelp =>
      'bark передає повідомлення між телефонами через невеликі радіопристрої, які називаються вузлами, без інтернету. Щоб почати, потрібні ім\'я, вузол у межах досяжності Bluetooth і контакт, якому можна написати.\n\nРешту пояснює посібник у меню.';

  @override
  String get startNameHelp =>
      'Ваше ім\'я стоїть на вашій картці, яку ви даєте тим, хто має вам писати. Його можна змінити в налаштуваннях.';

  @override
  String get startNodeHelp =>
      'Вузол — це невелике радіо, яке переносить ваші повідомлення. Телефон зв\'язується з ним через Bluetooth, на відстані кімнати чи двох.\n\nЯкщо власного вузла немає, застосунок сам користується публічним вузлом поблизу. Щоб користуватися своїм: Налаштування, Шукати, потім Створити пару поруч із ним, і введіть код з його екрана.';

  @override
  String get startContactHelp =>
      'Щоб написати людині, потрібна її картка, QR-код у її застосунку, а їй потрібна ваша, щоб відповісти.\n\nУ розділі «Контакти» відскануйте її картку або вставте надіслану. «Моя картка» показує вашу, щоб її відсканували чи поділилися нею.';

  @override
  String barHearsNoOne(String node) {
    return '$node нікого не чує після оновлення';
  }

  @override
  String get barHearsNoOneWhy =>
      'Нова прошивка могла вивести з ладу радіо. Натисніть, щоб повернути попередню.';

  @override
  String barAppOut(int version) {
    return 'Вийшла версія застосунку $version';
  }

  @override
  String get barTapToInstall => 'Натисніть, щоб встановити.';

  @override
  String get barDownloading => 'Завантаження…';

  @override
  String barDownloadingPercent(int percent) {
    return 'Завантаження… $percent%';
  }

  @override
  String get barDownloaded => 'Завантажено. Натисніть, щоб встановити.';

  @override
  String get barDownloadFailed =>
      'Не вдалося завантажити. Натисніть, щоб спробувати знову.';

  @override
  String get barInstallerFailed =>
      'Не вдалося відкрити встановлення. Натисніть, щоб спробувати знову.';

  @override
  String barFirmwareOut(int version) {
    return 'Вийшла прошивка вузла $version';
  }

  @override
  String get barTapToUpdate => 'Натисніть, щоб оновити вузол.';

  @override
  String get barHide => 'Сховати';

  @override
  String get archivedNothing =>
      'В архіві нічого немає. Проведіть пальцем по розмові чи контакту вбік, щоб заархівувати.';

  @override
  String get archivedConversations => 'Розмови';

  @override
  String get archivedUnarchive => 'Повернути з архіву';

  @override
  String get cancel => 'Скасувати';

  @override
  String get save => 'Зберегти';

  @override
  String get notNow => 'Не зараз';

  @override
  String get timeJustNow => 'щойно';

  @override
  String timeMinutesAgo(int minutes) {
    return '$minutes хв тому';
  }

  @override
  String timeHoursAgo(int hours) {
    return '$hours год тому';
  }

  @override
  String timeDaysAgo(int days) {
    String _temp0 = intl.Intl.pluralLogic(
      days,
      locale: localeName,
      other: '$days дня тому',
      many: '$days днів тому',
      few: '$days дні тому',
      one: '$days день тому',
    );
    return '$_temp0';
  }

  @override
  String get timeNever => 'ніколи';

  @override
  String get timeToday => 'сьогодні';

  @override
  String get timeYesterday => 'вчора';

  @override
  String get sentQueued => 'чекає на вузол';

  @override
  String get sentWriting => 'передається вузлу';

  @override
  String get sentTaken => 'надіслано в мережу';

  @override
  String get sentBusyNow => 'мережа зайнята, надсилаємо знову';

  @override
  String sentBusyIn(String wait) {
    return 'мережа зайнята, знову надішлемо через $wait';
  }

  @override
  String get sentRefused => 'вузол відхилив';

  @override
  String get sentNoNeighbour =>
      'вузол не чує жодного іншого, надішлемо, щойно почує';

  @override
  String get sentNoPath => 'шляху не знайдено';

  @override
  String sentPartsSent(int taken, int total) {
    return 'надіслано $taken з $total';
  }

  @override
  String sentPartsArrived(int arrived, int total) {
    return 'дійшло $arrived з $total';
  }

  @override
  String sentPartProblem(int part, String state) {
    return 'частина $part: $state';
  }

  @override
  String get sentQueuedHelp =>
      'Чекає в телефоні, доки підключиться вузол, готовий його прийняти.';

  @override
  String get sentWritingHelp => 'Телефон передає його вузлу.';

  @override
  String get sentTakenHelp =>
      'Вузол отримав його й передає далі. Дві галочки означають, що воно дійшло до вузла одержувача. Одна галочка не означає, що воно загубилося: ця звістка повертається не завжди. Воно повернеться, якщо шляху туди не знайдено.';

  @override
  String get sentArrived => 'дійшло до вузла одержувача';

  @override
  String get sentArrivedHome => 'дійшло до дому одержувача';

  @override
  String get sentArrivedHelp =>
      'Вузол одержувача його прийняв; телефон одержувача отримає його, коли під\'єднається.';

  @override
  String get sentArrivedHomeHelp => 'Отримано домом';

  @override
  String get sentBusy => 'Мережа зайнята';

  @override
  String get sentBusyHelp =>
      'Мережа тимчасово повернула його. Застосунок сам надішле його знову, коли мине час очікування.';

  @override
  String get sentNoNeighbourHelp =>
      'Вузол зараз не чує жодного іншого вузла. Застосунок сам надішле його знову, щойно вузол почує інший.';

  @override
  String get sentNoPathHelp =>
      'Мережа не знайшла шляху до вузла одержувача. Маршрути змінюються.';

  @override
  String get sentNoPathAgainHelp =>
      '«Надіслати знову» пробує ще раз; одержувач не побачить його двічі.';

  @override
  String get sentNotFound => 'одержувача не знайдено';

  @override
  String get sentNotFoundHelp =>
      'Вузол одержувача його не взяв: можливо, вузол вимкнено або він деінде. Іноді повідомлення все ж доходить іншим шляхом.';

  @override
  String get sentNotFoundAgainHelp =>
      'Спробуйте пізніше через «Надіслати знову»; одержувач не побачить його двічі.';

  @override
  String get sentAgainNoMore => 'Надіслано стільки разів, скільки можна';

  @override
  String get sentRefusedHelp =>
      'Вузол не приймає повідомлення в такому вигляді: це помилка застосунку чи вузла. «Скасувати» видаляє його; «Налагодження» показує причину.';

  @override
  String get sentReaction => 'Реакція одержувача';

  @override
  String get sentReactionHelp =>
      'Емодзі в кутку повідомлення, якщо одержувач його вибрав.';

  @override
  String get receivedYourReaction => 'Ваша реакція';

  @override
  String get receivedYourReactionHelp =>
      'Натисніть і утримуйте повідомлення, щоб відреагувати емодзі або скопіювати його. Відправник побачить реакцію, щойно вона дійде. Щоб змінити, виберіть іншу.';

  @override
  String get receivedFirst => 'Перше повідомлення';

  @override
  String get receivedFirstHelp =>
      'Перше повідомлення міг надіслати будь-хто з вашою карткою, тож немає певності, від кого воно.';

  @override
  String get receivedMailbox => 'З вашої поштової скриньки';

  @override
  String get receivedMailboxHelp =>
      'Воно чекало на вашому домашньому вузлі, який переслав його вам.';

  @override
  String get receivedParts => 'Частини';

  @override
  String get receivedPartsHelp =>
      'Довге повідомлення надходить частинами, у будь-якому порядку. Курсив позначає частину, якої ще немає.';

  @override
  String get receivedTime => 'Час';

  @override
  String get receivedTimeHelp =>
      'Коли воно надійшло. Коли його написано, видно в розділі «Це повідомлення».';

  @override
  String get commonThisMessage => 'Це повідомлення';

  @override
  String commonNotPaired(String reason) {
    return '$reason. Ви й далі тут гість.';
  }

  @override
  String commonPairingFailed(String error) {
    return 'Не вдалося створити пару: $error. Ви й далі тут гість.';
  }

  @override
  String commonGift(String name, String node) {
    return '$name пропонує вам дім на $node';
  }

  @override
  String get commonGiftTitle => 'Дім у подарунок';

  @override
  String get commonGiftHelp =>
      'Власник домашнього вузла додав вас туди. Якщо ви ним скористаєтеся, це буде ваш дім: він зберігатиме повідомлення для вас, поки вас немає, а на вашій картці буде його адреса, тож ваші контакти отримають нову картку.\n\nДім, який був у вас раніше, надішле вам пошту, а потім забуде вас.';

  @override
  String get commonUseGift => 'Прийняти';

  @override
  String failed(String error) {
    return 'Не вдалося: $error';
  }

  @override
  String get commonHomeOffer => 'Дому ще немає: зробити цей вузол вашим домом?';

  @override
  String get commonHomeOfferHelp =>
      'Дім зберігає повідомлення для вас, поки вас немає. «Зробити домом» спершу створює пару телефону з вузлом за кодом на його екрані.';

  @override
  String get setHome => 'Зробити домом';

  @override
  String get commonBluetoothSettings => 'Налаштування Bluetooth';

  @override
  String commonBluetoothSettingsFailed(String error) {
    return 'Не вдалося відкрити налаштування Bluetooth: $error';
  }

  @override
  String homeCheckWaiting(String wait) {
    return 'Чекаємо відповіді вашого домашнього вузла, щонайбільше $wait';
  }

  @override
  String get homeCheckToGo => 'Чекаємо нагоди запитати ваш дім';

  @override
  String homeCheckOtherToGo(String node) {
    return 'Чекаємо нагоди запитати $node';
  }

  @override
  String get homeCheck => 'Перевірити зараз';

  @override
  String get commonCardNoHome => 'Ваша картка змінилася: немає дому';

  @override
  String get commonCardNewHome => 'Ваша картка змінилася: нова адреса дому';

  @override
  String commonCardOld(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: 'Стару картку мають $count ваших контактів.',
      many: 'Стару картку мають $count ваших контактів.',
      few: 'Стару картку мають $count ваші контакти.',
      one: 'Стару картку має $count ваш контакт.',
    );
    return '$_temp0';
  }

  @override
  String get commonCardQueued => 'Ваша картка чекає на надсилання';

  @override
  String commonCardFailed(String error) {
    return 'Не вдалося надіслати картку: $error';
  }

  @override
  String get commonSendCard => 'Надіслати мою картку';

  @override
  String get commonMyName => 'Моє ім\'я';

  @override
  String commonAbout(String title) {
    return 'Довідка: $title';
  }

  @override
  String get commonWhyThisNode => 'Чому цей вузол';

  @override
  String get commonWhyBluetooth =>
      'bark надсилає повідомлення через Bluetooth на вузол поруч із вами. Далі запитає Android.';

  @override
  String get commonContinue => 'Продовжити';

  @override
  String get statusPublicNode => 'публічний вузол';

  @override
  String statusLooking(String node) {
    return 'Не підключено. Шукаємо $node; повідомлення чекають на телефоні';
  }

  @override
  String statusBluetoothOff(String node) {
    return 'Не підключено. Bluetooth вимкнено: увімкніть його, щоб знайти $node';
  }

  @override
  String get statusNotLooking =>
      'Не підключено. Повідомлення чекають на телефоні';

  @override
  String statusGuestFor30s(String node) {
    return 'Підключено до $node як гість на 30 с';
  }

  @override
  String statusGuestFor30sInstalling(String node, int version) {
    return 'Підключено до $node як гість на 30 с, встановлюється версія $version';
  }

  @override
  String statusGuestFor30sUpdated(String node, int version) {
    return 'Підключено до $node як гість на 30 с, оновлено до версії $version';
  }

  @override
  String statusGuest(String node) {
    return 'Користуєтеся $node як гість';
  }

  @override
  String statusGuestInstalling(String node, int version) {
    return 'Користуєтеся $node як гість, встановлюється версія $version';
  }

  @override
  String statusGuestUpdated(String node, int version) {
    return 'Користуєтеся $node як гість, оновлено до версії $version';
  }

  @override
  String statusAtHome(String node) {
    return 'Підключено до вашого дому, $node';
  }

  @override
  String statusAtHomeInstalling(String node, int version) {
    return 'Підключено до вашого дому, $node, встановлюється версія $version';
  }

  @override
  String statusAtHomeUpdated(String node, int version) {
    return 'Підключено до вашого дому, $node, оновлено до версії $version';
  }

  @override
  String statusPaired(String node) {
    return 'Підключено до спареного вузла $node';
  }

  @override
  String statusPairedInstalling(String node, int version) {
    return 'Підключено до спареного вузла $node, встановлюється версія $version';
  }

  @override
  String statusPairedUpdated(String node, int version) {
    return 'Підключено до спареного вузла $node, оновлено до версії $version';
  }

  @override
  String statusHomeAt(String node) {
    return 'Дім: $node';
  }

  @override
  String statusStarting(String wait) {
    return 'Запуск, $wait';
  }

  @override
  String get statusHearsNone =>
      'Не чує інших вузлів: повідомлення чекають у телефоні';

  @override
  String get statusHearsNoneNow => 'Зараз не чує інших вузлів';

  @override
  String get statusNoRelay =>
      'Немає ретранслятора поблизу: повідомлення чекають у телефоні';

  @override
  String get statusNoRelayNow => 'Немає ретранслятора поблизу';

  @override
  String get statusNoPlace =>
      'Ще немає місця: вузлу потрібна позиція з GPS або точка на карті, перш ніж він зможе надсилати.';

  @override
  String get nodeNoFlash =>
      'Мікросхема пам\'яті не працює. На цьому вузлі немає поштової скриньки й оновлень.';

  @override
  String statusHears(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: 'Чує $count вузла',
      many: 'Чує $count вузлів',
      few: 'Чує $count вузли',
      one: 'Чує $count вузол',
    );
    return '$_temp0';
  }

  @override
  String get signalUnknown => 'сигнал невідомий';

  @override
  String get signalStrong => 'сильний сигнал';

  @override
  String get signalFair => 'середній сигнал';

  @override
  String get signalWeak => 'слабкий сигнал';

  @override
  String connectionLostOne(String node) {
    return '$node не знає цього телефону: створіть із ним пару знову в Налаштуваннях.';
  }

  @override
  String connectionLostMany(String nodes) {
    return '$nodes не знають цього телефону: створіть із ними пару знову в Налаштуваннях.';
  }

  @override
  String connectionUnservedOne(String node) {
    return '$node поки не можна використати: його або цей застосунок треба оновити. Натисніть на нього в Налаштуваннях, щоб спробувати знову.';
  }

  @override
  String connectionUnservedMany(String nodes) {
    return '$nodes поки не можна використати: їх або цей застосунок треба оновити. Натисніть на один із них у Налаштуваннях, щоб спробувати знову.';
  }

  @override
  String get connectionAtHome =>
      'Ваш дім. Телефон лишається підключеним, поки вузол поруч, тож повідомлення приходять одразу, навіть із вимкненим екраном. Телефон завжди підключається спершу до вашого дому.';

  @override
  String get connectionPaired =>
      'Вузол, з яким ви спарені. Телефон лишається підключеним, поки вузол поруч.';

  @override
  String get connectionPairedNoHome =>
      'Без дому ваша картка вказує на цей вузол, поки ви ним користуєтеся.';

  @override
  String get connectionPairedHome =>
      'Повідомлення для вас самі приходять сюди з вашого дому, приблизно за десять хвилин після того, як ви десь зупинилися.';

  @override
  String get connectionMovesHome =>
      'Коли ваш дім поруч, телефон переходить до нього протягом хвилини.';

  @override
  String get connectionTappedGuest =>
      'Чужий публічний вузол, який ви вибрали. Він обслуговує одного гостя за раз і розриває зв\'язок гостя через 30 секунд; потім телефон сам вибирає вузол.';

  @override
  String get connectionGuestWeak =>
      'Ваші спарені вузли тут чути надто слабко, тож телефон користується цим публічним вузлом, доки добре не почує один із них.';

  @override
  String get connectionGuestAway =>
      'Жоден із ваших спарених вузлів не був поруч уже 30 секунд, тож телефон користується цим публічним вузлом, доки не почує один із них.';

  @override
  String get connectionGuestNoneNear =>
      'Жодного вашого вузла поруч немає, тож телефон користується цим публічним вузлом, який належить комусь іншому.';

  @override
  String get connectionGuestVisits =>
      'Як гість телефон підключається приблизно раз на хвилину й одразу, коли ви надсилаєте. Відповіді на повідомлення, надіслані звідси, приходять сюди.';

  @override
  String get connectionBluetoothOff =>
      'Bluetooth вимкнено. Повідомлення чекають на телефоні, доки ви його не ввімкнете й поруч не буде вузла.';

  @override
  String get connectionLookPublic =>
      'Немає вашого вузла, тож телефон кожні 15 секунд шукає публічний вузол, щоб користуватися ним як гість.';

  @override
  String get connectionLookPaired =>
      'Телефон кожні 15 секунд шукає ваші спарені вузли, спершу ваш дім. Якщо за 30 секунд жодного немає, він тим часом користується публічним вузлом як гість.';

  @override
  String get connectionNotLooking =>
      'Телефон не шукає: ви зупинили пошук, або йому ще не дозволено Bluetooth. Натисніть на вузол у Налаштуваннях, щоб підключитися.';

  @override
  String get notifyTextsArrive =>
      'Повідомлення приходять і з вимкненим екраном';

  @override
  String get notifyChecks => 'Шукає нові повідомлення кожні 1–10 хвилин';

  @override
  String get notifyOutInReach =>
      'Повідомлення з черги буде надіслано, щойно вузол буде поруч';

  @override
  String get notifyOutBluetooth =>
      'Повідомлення з черги буде надіслано, щойно ввімкнеться Bluetooth';

  @override
  String get notifyUnnamed => 'Без імені';

  @override
  String get notifyChannel => 'Повідомлення';

  @override
  String get notifyChannelAbout => 'Повідомлення від контакту';

  @override
  String get notifyLinkChannel => 'Зв\'язок із вузлом';

  @override
  String get notifyLinkChannelAbout =>
      'Показується, поки застосунок тримає зв\'язок із вузлом або шукає його';

  @override
  String get you => 'Ви';

  @override
  String get threadRemovedContact => 'Видалений контакт';

  @override
  String threadPartMissing(int part, int total) {
    return 'частини $part з $total ще немає';
  }

  @override
  String get threadUnverifiedMark =>
      'Прийшло як перше повідомлення, яке міг надіслати будь-хто';

  @override
  String get threadToNode => 'На вузол';

  @override
  String get threadWhatMarksMean => 'Що означають позначки';

  @override
  String get threadSealed => 'Зашифровано';

  @override
  String get threadSealedForThem => 'лише для одержувача';

  @override
  String get threadSealedIntroOut => 'як перше повідомлення, з вашою карткою';

  @override
  String get threadSealedForYou => 'від відправника, лише для вас';

  @override
  String get threadSealedIntroIn => 'для вас, як перше повідомлення';

  @override
  String get threadWritten => 'Написано';

  @override
  String get threadPartsHere => 'Отримані частини';

  @override
  String threadPartsOf(int here, int total) {
    return '$here з $total';
  }

  @override
  String threadNotSent(String error) {
    return 'Не надіслано: $error';
  }

  @override
  String get threadNotWritten => 'Повідомлень ще не було';

  @override
  String threadLastWrote(String ago) {
    return 'Останнє повідомлення $ago';
  }

  @override
  String threadLastWroteHome(String ago) {
    return 'Останнє повідомлення $ago, з дому';
  }

  @override
  String threadLastWroteAway(String ago) {
    return 'Останнє повідомлення $ago, не з дому';
  }

  @override
  String get threadRename => 'Перейменувати';

  @override
  String get threadShareHome => 'Поділитися домашнім вузлом';

  @override
  String get threadArchiveConversation => 'Архівувати розмову';

  @override
  String contactArchived(String name) {
    return '$name: контакт заархівовано';
  }

  @override
  String get threadArchiveContact => 'Архівувати контакт';

  @override
  String threadRemoveTitle(String name) {
    return 'Видалити контакт $name?';
  }

  @override
  String get threadRemoveHow =>
      'Повідомлення лишаться. Щоб написати знову, додайте картку ще раз.';

  @override
  String get remove => 'Видалити';

  @override
  String get threadRemoveContact => 'Видалити контакт';

  @override
  String get threadNotVerified =>
      'Ще не перевірено: перша відповідь підтвердить, що це та людина.';

  @override
  String get threadIsArchived => 'Цю розмову заархівовано.';

  @override
  String get threadWasRemoved => 'Цей контакт видалено.';

  @override
  String threadNoNode(String name) {
    return 'У картці контакту $name ще немає вузла: попросіть нову.';
  }

  @override
  String get threadTheirAppOld =>
      'Їхній застосунок надто старий, щоб читати ваші повідомлення. Ви зможете писати, коли його оновлять.';

  @override
  String get name => 'Ім\'я';

  @override
  String threadParts(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count частини',
      many: '$count частин',
      few: '$count частини',
      one: '$count частина',
    );
    return '$_temp0';
  }

  @override
  String threadTooManyParts(int count, int max) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count частини, щонайбільше $max',
      many: '$count частин, щонайбільше $max',
      few: '$count частини, щонайбільше $max',
      one: '$count частина, щонайбільше $max',
    );
    return '$_temp0';
  }

  @override
  String get threadHint => 'Повідомлення';

  @override
  String get threadSend => 'Надіслати';

  @override
  String threadTheyReacted(String emoji) {
    return 'Реакція одержувача: $emoji';
  }

  @override
  String threadYouReacted(String emoji) {
    return 'Ваша реакція: $emoji';
  }

  @override
  String get threadCopy => 'Копіювати текст';

  @override
  String get threadToWhere => 'Туди, де людина була';

  @override
  String get threadToHome => 'До дому контакту';

  @override
  String get threadCancelSending => 'Скасувати надсилання';

  @override
  String get threadReact => 'Відреагувати';

  @override
  String get threadSendAgain => 'Надіслати знову';

  @override
  String get threadTakenMark => 'Надіслано в мережу';

  @override
  String threadReactionSeen(String name) {
    return '$name побачить вашу реакцію на своє повідомлення, щойно вона дійде.';
  }

  @override
  String get emojiSearch => 'Шукати емодзі за англійською назвою';

  @override
  String get emojiNone => 'Немає емодзі з такою назвою.';

  @override
  String get emojiSmileys => 'Смайлики та емоції';

  @override
  String get emojiPeople => 'Люди та тіло';

  @override
  String get emojiAnimals => 'Тварини та природа';

  @override
  String get emojiFood => 'Їжа та напої';

  @override
  String get emojiTravel => 'Подорожі та місця';

  @override
  String get emojiActivities => 'Дозвілля';

  @override
  String get emojiObjects => 'Предмети';

  @override
  String get emojiSymbols => 'Символи';

  @override
  String get emojiFlags => 'Прапори';

  @override
  String get sendNoReturnAddress => 'ще немає адреси для відповіді';

  @override
  String sendNoAddress(String name) {
    return 'у контакту $name ще немає адреси';
  }

  @override
  String get sendTheirAppOld =>
      'їхній застосунок надто старий, щоб його прочитати';

  @override
  String get sendAgainCardGrown =>
      'ваша картка змінилася, відколи ви це написали, і текст більше не вміщується разом із нею. Напишіть його знову';

  @override
  String sendTooLong(int count, int max) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: 'задовге: $count частини, щонайбільше $max',
      many: 'задовге: $count частин, щонайбільше $max',
      few: 'задовге: $count частини, щонайбільше $max',
      one: 'задовге: $count частина, щонайбільше $max',
    );
    return '$_temp0';
  }

  @override
  String get sendCharTooLong => 'символ задовгий для надсилання';

  @override
  String sendTextNoPath(String name) {
    return 'Ваше повідомлення до контакту $name не знайшло шляху.';
  }

  @override
  String sendTextNotFound(String name) {
    return 'Ваше повідомлення не знайшло контакт $name.';
  }

  @override
  String sendReactionNoPath(String emoji, String name) {
    return 'Ваша реакція $emoji не знайшла шляху до контакту $name.';
  }

  @override
  String sendCardNoPath(String name) {
    return 'Ваша картка не знайшла шляху до контакту $name.';
  }

  @override
  String sendHomeNoPath(String name) {
    return 'Дім, який ви дали контакту $name, не знайшов до нього шляху.';
  }

  @override
  String sessionBadValue(String error) {
    return 'Вузол надіслав значення, яке застосунок не може прочитати: $error';
  }

  @override
  String sessionReadFailed(String error) {
    return 'Не вдалося зчитати дані з вузла: $error';
  }

  @override
  String get notConnected => 'немає підключення';

  @override
  String sessionPairedOnly(String what) {
    return '$what доступне лише спареному телефону';
  }

  @override
  String get sessionHomeTaken =>
      'Ваш дім більше не зберігає вашу пошту. Задайте його знову в Налаштуваннях.';

  @override
  String sendFailed(String error) {
    return 'Не вдалося надіслати: $error';
  }

  @override
  String get sessionConfirmFailed =>
      'Не вдалося позначити вашу пошту на вузлі як прочитану.';

  @override
  String sessionInboxFailed(String error) {
    return 'Не вдалося зчитати вхідні: $error';
  }

  @override
  String sessionPlaceFailed(String error) {
    return 'Не вдалося задати місце вузла: $error';
  }

  @override
  String get sessionNoNewMail => 'Нової пошти немає';

  @override
  String sessionClockNone(String offset) {
    return 'часу немає, часовий пояс $offset';
  }

  @override
  String sessionClockGps(String time, String offset) {
    return '$time з GPS, часовий пояс $offset';
  }

  @override
  String sessionClockPhone(String time, String offset) {
    return '$time з телефону, часовий пояс $offset';
  }

  @override
  String get card => 'Картка';

  @override
  String get scanTheirCard => 'Сканувати картку';

  @override
  String get contactsNone =>
      'Контактів ще немає. Натисніть «Додати контакт» і відскануйте картку людини.';

  @override
  String contactsArchived(int count) {
    return '$count в архіві';
  }

  @override
  String get contactsAdd => 'Додати контакт';

  @override
  String get contactsNotVerified => 'Ще не перевірено';

  @override
  String get contactsHasHome => 'Має домашній вузол';

  @override
  String get contactsTemporaryNoNode => 'тимчасова: вузол ще невідомий';

  @override
  String contactsTemporaryAt(String ago) {
    return 'тимчасова: на вузлі, яким користувалися $ago';
  }

  @override
  String get contactsPasteHelp => 'Або вставте картку, яку вам надіслали';

  @override
  String get homeNode => 'Домашній вузол';

  @override
  String get contactsNoHomeNoNode => 'поки немає: попросіть нову картку';

  @override
  String get contactsNoHomeTemporary => 'немає: тимчасова картка';

  @override
  String contactsBadPaste(String error, String prefix) {
    return '$error. Вставте картку: вона починається з $prefix';
  }

  @override
  String contactsUnnamed(String start) {
    return 'Без імені ($start…)';
  }

  @override
  String get cardShare => 'Поділитися';

  @override
  String cardShareFailed(String error) {
    return 'Не вдалося поділитися: $error';
  }

  @override
  String get nameNotSet => 'не вказано';

  @override
  String get changeName => 'Змінити';

  @override
  String get cardDetails => 'Подробиці';

  @override
  String get myIdentity => 'Моя особа';

  @override
  String get cardCopyIdentity => 'Копіювати особу';

  @override
  String get cardIdentityCopied => 'Особу скопійовано';

  @override
  String get cardHomeAddress => 'Адреса дому';

  @override
  String get cardCopyAddress => 'Копіювати адресу';

  @override
  String get cardAddressCopied => 'Адресу скопійовано';

  @override
  String get cardNodeNow => 'Вузол, яким я користуюся зараз';

  @override
  String get cardNodeLast => 'Мій останній вузол';

  @override
  String get cardCopyNode => 'Копіювати вузол';

  @override
  String get cardNodeCopied => 'Вузол скопійовано';

  @override
  String get cardCopyCard => 'Копіювати картку';

  @override
  String get cardCardCopied => 'Картку скопійовано';

  @override
  String get cardNameFirst =>
      'Спершу вкажіть своє ім\'я: тому, хто скануватиме вашу картку, треба його знати.';

  @override
  String get cardSetName => 'Вказати своє ім\'я';

  @override
  String get cardTemporaryHow =>
      'Тимчасова картка: без домашнього вузла вона вказує на вузол, яким ви користуєтеся зараз. Задайте дім у Налаштуваннях.';

  @override
  String get cardTemporaryLast =>
      'Тимчасова картка: без домашнього вузла вона вказує на вузол, яким ви користувалися востаннє. Задайте дім у Налаштуваннях.';

  @override
  String get cardTemporaryNone =>
      'Тимчасова картка: без домашнього вузла, поки ви не користувалися жодним вузлом, вона ні на що не вказує. Задайте дім у Налаштуваннях.';

  @override
  String get cardHomeHow => 'Вона містить адресу вашого домашнього вузла.';

  @override
  String get cardTemporary => 'Тимчасова картка';

  @override
  String get cardTemporaryMark => 'ТИМЧАСОВА';

  @override
  String get cardNot => 'Це не картка';

  @override
  String get cardNewer =>
      'Ця картка з новішого bark. Оновіть застосунок, щоб її додати.';

  @override
  String get cardNameTooLong => 'Ім\'я задовге';

  @override
  String get scanTitle => 'Сканування картки';

  @override
  String get scanNoCamera =>
      'Немає доступу до камери. Дозвольте його в налаштуваннях телефону або вставте картку.';

  @override
  String get scanPoint => 'Наведіть камеру на картку на екрані іншого телефону';

  @override
  String get factRole =>
      'Ретранслятор зазвичай має зовнішнє живлення, наприклад USB, і слухає весь час, передаючи повідомлення для вузлів довкола. Сонний вузол працює від батареї: він прокидається лише ненадовго, а надсилає й отримує через ретранслятор поблизу, свій якір. Якщо утримувати кнопку вузла, він змінює роль до наступної зміни живлення.';

  @override
  String get factMoving =>
      'Вузол визначає це сам за допомогою GPS: якщо понад хвилину його позиції віддалені від місця, де він стояв, вважається, що його носять, а після чотирьох годин на одному місці він знову вважається нерухомим. Місце вузла, який носять, береться з його GPS, і він не зберігає нової пошти для інших, бо може скоро зникнути. Якщо задати його місце в Налаштуваннях застосунку, він одразу вважатиметься нерухомим.';

  @override
  String get factAnchor =>
      'Сонний вузол надсилає й отримує через один ретранслятор поблизу, свій якір: якір зберігає його пошту й передає її щоразу, коли вузол прокидається, а адреса сонного вузла — це місце його якоря. Без якоря він сам зберігає й передає повідомлення.';

  @override
  String get factPlace =>
      'Повідомлення знаходять вузол за його адресою: позицією та ID вузла. Позиція ретранслятора — це його місце, з GPS, якщо тільки хтось не задав його в Налаштуваннях застосунку, тоді діє задане; жодне повідомлення не дійде до ретранслятора, що ще не має місця. Сонний вузол з якорем знаходять за місцем його якоря, і власна позиція з GPS йому не потрібна.';

  @override
  String get factPower =>
      'USB означає зовнішнє живлення, від якого вузол може працювати ретранслятором весь час. Від батареї значення визначається за напругою елемента, тож воно приблизне; на панелі самого цього вузла це необроблене значення в мілівольтах. Коли лишається близько п\'ятої частини, заряд вважається низьким, і ретранслятор на батареї стає сонним, щоб зберегти решту.';

  @override
  String factLink(String fair, String good) {
    return 'Наскільки добре цей вузол чує інший: наскільки його сигнал вищий за радіошум тут. Нижче $fair дБ повне повідомлення часто губиться, коли сигнал слабшає, тож зв\'язок слабкий і використовується, лише коли іншого не лишилося; від $good дБ він добрий; між ними середній. Його виміряно в один бік: інший вузол може чути цей краще чи гірше.';
  }

  @override
  String get factLastHeard =>
      'Кожен вузол час від часу надсилає короткий сигнал присутності, де каже, хто він і де; цей вузол чує сигнал кожного сусіда раз на кілька хвилин. Сусід, якого не чути кілька хвилин поспіль, зникає зі списку.';

  @override
  String get factDistance =>
      'Пряма лінія від місця цього вузла до місця іншого, обчислена застосунком за двома позиціями, тож її показано, лише коли обидва мають місце. Дальність радіо залежить від висоти й від того, що стоїть між ними: ретранслятори на дахах чують один одного на відстані близько 3 км.';

  @override
  String get factKnown =>
      'Скільки вузлів чує цей вузол, за його власним підрахунком. Той, кого він чує добре, ймовірно, теж чує його; той, хто взяв від нього повідомлення, чує напевно.';

  @override
  String factGpsSignal(int floor) {
    return 'Наскільки сильно GPS вузла чує супутники, у дБ·Гц, за останнім вимірюванням, і як давно воно було: вузол, що стоїть на місці, дає GPS відпочити, тож вимірювання може бути давнім. Нижче $floor вузол не бере з нього позицію; відкрите небо дає близько 40. Перенесіть вузол туди, де значення вище, або задайте його місце вручну.';
  }

  @override
  String get factVersion =>
      'Версія прошивки, на якій працює вузол. Нова версія поширюється сама: вузол, що отримав її з телефону або через USB, передає її ретрансляторам довкола частинами, лишаючи канали повідомленням. Вузол приймає лише новішу версію, підписану проєктом, і поки збирає її, цей рядок показує, яку саме і скільки її блоків він має.';

  @override
  String get factExchanged =>
      'Цей вузол передав йому повідомлення, і той його прийняв. Це доводить, що зв\'язок працює в обидва боки: той вузол не лише чутно, він і сам чує цей.';

  @override
  String get factSkipped =>
      'Останнім часом він не відповідав цьому вузлу або просив зачекати. Повідомлення йдуть іншим шляхом, де можуть, а його спробують знову пізніше.';

  @override
  String get factPaired =>
      'Цей телефон спарений із цим вузлом: вузол надсилає ваші повідомлення в мережу й зберігає ті, що для вас, доки застосунок їх не прочитає. Лише спарений телефон бачить сусідів вузла на цій карті.';

  @override
  String get factRoleLabel => 'Роль';

  @override
  String get factMovingLabel => 'Рух';

  @override
  String get factAnchorLabel => 'Якір';

  @override
  String get factPlaceLabel => 'Місце';

  @override
  String get factPowerLabel => 'Живлення';

  @override
  String get factLinkLabel => 'Зв\'язок';

  @override
  String get factLastHeardLabel => 'Востаннє чути';

  @override
  String get factDistanceLabel => 'Відстань';

  @override
  String get factKnownLabel => 'Сусіди';

  @override
  String get gpsSignal => 'Сигнал GPS';

  @override
  String get factVersionLabel => 'Версія';

  @override
  String get factExchangedLabel => 'В обидва боки';

  @override
  String get factSkippedLabel => 'Поки що пропускають';

  @override
  String get factPairedLabel => 'Спарений';

  @override
  String get factRoleSleepyName => 'роль, сонний';

  @override
  String get factRoleRelayName => 'роль, ретранслятор';

  @override
  String get factMovingName => 'рух';

  @override
  String get factAnchorName => 'якір';

  @override
  String get factPlaceName => 'місце';

  @override
  String get factPlaceByPersonName => 'місце, задане вручну';

  @override
  String get factPlaceFromGpsName => 'місце, з GPS';

  @override
  String get factPlaceAnchorsName => 'місце, як у якоря';

  @override
  String get factPowerName => 'живлення';

  @override
  String get factBatteryName => 'батарея';

  @override
  String get factLinkGoodName => 'зв\'язок, добрий';

  @override
  String get factLinkFairName => 'зв\'язок, середній';

  @override
  String get factLinkWeakName => 'зв\'язок, слабкий';

  @override
  String get factLastHeardName => 'востаннє чути';

  @override
  String get factDistanceName => 'відстань';

  @override
  String get factKnownName => 'сусіди';

  @override
  String get factVersionName => 'версія прошивки';

  @override
  String get factPairedName => 'спарений';

  @override
  String get factExchangedName => 'чути в обидва боки';

  @override
  String get factSkippedName => 'поки що пропускають';

  @override
  String get factRoleSleepy =>
      'сонний: прокидається ненадовго, підтримує зв\'язок через свій якір';

  @override
  String get factRoleRelay => 'ретранслятор: передає чужі повідомлення';

  @override
  String get factCarried => 'його носять';

  @override
  String get factFixed => 'стоїть на місці';

  @override
  String get factAnchored => 'є';

  @override
  String factAnchoredTo(String node) {
    return '$node';
  }

  @override
  String get factNoAnchor => 'ще немає';

  @override
  String get factThisNodesAnchor => 'якір цього вузла';

  @override
  String get factNoPlace => 'ще немає';

  @override
  String get factPlaceUnknown => 'ще невідоме';

  @override
  String factPlaceByPerson(String place) {
    return 'задано вручну\n$place';
  }

  @override
  String factPlaceFromGps(String place) {
    return 'з GPS\n$place';
  }

  @override
  String factPlaceAnchors(String place) {
    return 'як у якоря\n$place';
  }

  @override
  String get factBatteryLow => 'низький заряд';

  @override
  String get notRead => 'не зчитано';

  @override
  String factPercent(int percent) {
    return '$percent%';
  }

  @override
  String millivolts(int voltage) {
    return '$voltage мВ';
  }

  @override
  String get noReading => 'немає вимірювань';

  @override
  String factGpsTooWeak(int signal) {
    return '$signal дБ·Гц · надто слабкий для позиції';
  }

  @override
  String factGpsEnough(int signal) {
    return '$signal дБ·Гц · досить для позиції';
  }

  @override
  String get factGpsNoSatellites => 'немає супутників';

  @override
  String factGpsAgo(String reading, String ago) {
    return '$reading, $ago';
  }

  @override
  String get factLinkGood => 'добрий';

  @override
  String get factLinkFair => 'середній';

  @override
  String get factLinkWeak => 'слабкий';

  @override
  String factLinkReading(String rssi, String quality) {
    return '$rssi дБм · $quality';
  }

  @override
  String factLinkDetail(String margin) {
    return 'Цей зв\'язок: $margin дБ над радіошумом.';
  }

  @override
  String timeSecondsAgo(int seconds) {
    return '$seconds с тому';
  }

  @override
  String factMetres(int metres) {
    return '$metres м';
  }

  @override
  String factKilometres(String kilometres) {
    return '$kilometres км';
  }

  @override
  String factKnownValue(int heard) {
    return 'чує $heard';
  }

  @override
  String factKnownDetail(int heard, int strong, int exchanged) {
    return 'Чує $heard; з них добре чути $strong, а повідомлення від нього взяли $exchanged.';
  }

  @override
  String factVersionGetting(
    String version,
    String gathers,
    int complete,
    int blocks,
  ) {
    return '$version · отримує $gathers $complete/$blocks';
  }

  @override
  String get factExchangedValue => 'він прийняв повідомлення від цього вузла';

  @override
  String get factSkippedValue => 'спробують знову пізніше';

  @override
  String get factPairedWithThis => 'з цим телефоном';

  @override
  String get mapShowMe => 'Показати, де я';

  @override
  String get mapLookNearby => 'Шукати вузли поблизу';

  @override
  String get mapLooking => 'Шукаємо вузли поблизу…';

  @override
  String get mapNoAirtime =>
      'Вузол мусить зачекати, перш ніж надсилати. Спробуйте трохи згодом.';

  @override
  String get mapCannotLook => 'Вузол зараз не може шукати. Спробуйте пізніше.';

  @override
  String get mapNoPlaceNoBurst =>
      'Вузол ще не має місця, тож запитує лише вузли, які вже чує.';

  @override
  String get mapNotConnected =>
      'Немає підключення до вузла: підключіться, щоб побачити його сусідів.';

  @override
  String get mapGuest =>
      'Ви підключені як гість: сусідів цього вузла бачить лише спарений із ним телефон.';

  @override
  String mapReadFailed(String error) {
    return 'Не вдалося зчитати сусідів: $error';
  }

  @override
  String get mapNothing =>
      'Вузол ще не має місця й не чув жодного сусіда: нема чого показувати.';

  @override
  String get nodeNeedsUpdate => 'Вузол потребує оновлення.';

  @override
  String get neighbourNeedsUpdate => 'Цей сусід потребує оновлення.';

  @override
  String get neighboursNeedUpdate => 'Сусіди потребують оновлення.';

  @override
  String get sentNodeNeedsUpdate =>
      'вузол потребує оновлення, надішлемо, щойно зможе';

  @override
  String get sentNeighboursNeedUpdate =>
      'сусіди потребують оновлення, надішлемо, щойно зможуть';

  @override
  String get sentAgainWhenItCan =>
      'Застосунок сам надішле його знову, щойно вузол зможе.';

  @override
  String get mapNeighboursListed =>
      'Вузол ще не знає, де він, тож його сусідів подано списком, а не на карті.';

  @override
  String get mapAttribution => '© учасники OpenStreetMap';

  @override
  String get mapNoPlaceNoLines =>
      'Вузол не має власного місця. Торкніться шпильки вгорі, щоб показати його там, де ваш телефон.';

  @override
  String get mapNoPlaceAtYou => 'Вузол показано там, де ваш телефон.';

  @override
  String mapNeighboursUnknown(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other:
          '$count сусіда: їх показано біля цього вузла, доки вузол сам не знатиме, де він',
      many:
          '$count сусідів: їх показано біля цього вузла, доки вузол сам не знатиме, де він',
      few:
          '$count сусіди: їх показано біля цього вузла, доки вузол сам не знатиме, де він',
      one:
          '$count сусід: його показано біля цього вузла, доки вузол сам не знатиме, де він',
    );
    return '$_temp0';
  }

  @override
  String get mapNoTiles =>
      'Карти немає: немає інтернету, а цю місцевість не збережено.';

  @override
  String mapLastReadFailed(String error) {
    return 'Останнє зчитування не вдалося: $error';
  }

  @override
  String get mapKindSleepy => 'сонний';

  @override
  String get mapKindRelay => 'ретранслятор';

  @override
  String get mapThisNode => 'цей вузол';

  @override
  String get mapAsking => 'Запитуємо в нього живлення, сусідів і версію…';

  @override
  String get mapNoAnswerSleepy =>
      'Він не відповів: між пробудженнями він спить.';

  @override
  String get mapNoAnswer => 'Він не відповів.';

  @override
  String get mapNoLongerHeard => 'Більше не серед сусідів цього вузла.';

  @override
  String mapNodesHere(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count вузла тут',
      many: '$count вузлів тут',
      few: '$count вузли тут',
      one: '$count вузол тут',
    );
    return '$_temp0';
  }

  @override
  String mapNodesHereNamed(int count, String names) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count вузла тут: $names',
      many: '$count вузлів тут: $names',
      few: '$count вузли тут: $names',
      one: '$count вузол тут: $names',
    );
    return '$_temp0';
  }

  @override
  String mapNeighboursRead(int count, String time) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count сусіда, зчитано $time',
      many: '$count сусідів, зчитано $time',
      few: '$count сусіди, зчитано $time',
      one: '$count сусід, зчитано $time',
    );
    return '$_temp0';
  }

  @override
  String get mapLegend => 'Умовні позначення';

  @override
  String get mapBandGood => 'добрий зв\'язок';

  @override
  String get mapBandFair => 'середній зв\'язок';

  @override
  String get mapBandWeak => 'слабкий зв\'язок';

  @override
  String get mapLegendRelay => 'ретранслятор';

  @override
  String get mapLegendSleepy => 'сонний вузол';

  @override
  String get mapLegendCarried => 'вузол, який носять';

  @override
  String get mapLegendShared => 'вузли в одному місці';

  @override
  String get mapLegendSkipped => 'поки що пропускають';

  @override
  String get mapLegendYou =>
      'ви: ваша позиція лишається на цьому телефоні, її ніколи не надсилають і не зберігають';

  @override
  String mapHomeOf(String names) {
    return 'Дім: $names';
  }

  @override
  String get mapYou => 'ви';

  @override
  String mapLastSeen(String names) {
    return 'Востаннє бачили: $names';
  }

  @override
  String mapSeenAgo(String name, String ago) {
    return '$name $ago';
  }

  @override
  String get ok => 'OK';

  @override
  String get debug => 'Налагодження';

  @override
  String get debugMe => 'Я';

  @override
  String get debugBench => 'Стенд';

  @override
  String get debugStatus => 'Стан';

  @override
  String get debugGivenBackHeading => 'Повернуто';

  @override
  String get debugConnectPaired =>
      'Підключіть спарений вузол, щоб вибрати файл прошивки.';

  @override
  String get debugPickFirmware => 'Вибрати файл прошивки';

  @override
  String get debugValue => 'Значення';

  @override
  String get debugEmpty => 'порожньо';

  @override
  String debugGivenBack(String id, String why, int wait) {
    return '$id, $why, чекати $wait с';
  }

  @override
  String get debugSent => 'Надіслані';

  @override
  String get debugReceived => 'Отримані';

  @override
  String get debugLog => 'Журнал';

  @override
  String get debugNone => 'Немає';

  @override
  String get debugNothingYet => 'Поки нічого';

  @override
  String get debugIdentity => 'Особа';

  @override
  String get debugNoValue => 'немає';

  @override
  String get debugUnsentAtHome => 'Скринька: лишилося вдома';

  @override
  String get debugFetchRounds => 'Запити пошти';

  @override
  String get debugLastSent => 'Останнє надіслане';

  @override
  String get debugAppVersion => 'Версія застосунку';

  @override
  String get debugDevBuild => 'збірка для розробки';

  @override
  String get debugLatestRelease => 'Останній випуск';

  @override
  String get debugNotKnown => 'невідомо';

  @override
  String debugRelease(int release, int app, int firmware, String checked) {
    return '$release, застосунок $app, прошивка $firmware, перевірено $checked';
  }

  @override
  String get debugName => 'Назва';

  @override
  String get debugNodeId => 'ID вузла';

  @override
  String get debugLink => 'Зв\'язок';

  @override
  String get debugLinkGuest => 'гостя';

  @override
  String get debugLinkPaired => 'спареного телефону';

  @override
  String get debugLinkVersion => 'Версія зв\'язку';

  @override
  String get debugFirmwareImage => 'Прошивка';

  @override
  String get debugClock => 'Годинник';

  @override
  String get debugPublic => 'Публічний';

  @override
  String get debugYes => 'так';

  @override
  String get debugNo => 'ні';

  @override
  String get debugPublicGuest => 'так: його знайшов гість';

  @override
  String get debugHome => 'Дім';

  @override
  String get debugAddress => 'Адреса';

  @override
  String get debugNoAddress => 'ще немає';

  @override
  String get debugAddressCopied => 'Адресу скопійовано';

  @override
  String get debugStatusNotRead => 'Не зчитано';

  @override
  String get debugReady => 'Готовий прийняти повідомлення';

  @override
  String get debugExternalPower => 'Зовнішнє живлення';

  @override
  String get debugSleepy => 'Сонний';

  @override
  String get debugCarried => 'Його носять';

  @override
  String get debugMapPoint => 'Позицію задано вручну';

  @override
  String get debugAnchorless => 'Без якоря';

  @override
  String get debugFirstRotation => 'Перша ротація';

  @override
  String debugRotationRunning(String left) {
    return 'триває, лишилося $left';
  }

  @override
  String get debugRotationOver => 'завершено';

  @override
  String get debugRelaysKnown => 'Відомі ретранслятори';

  @override
  String get debugNeighboursHeard => 'Чутні сусіди';

  @override
  String get debugAddressPosition => 'Позиція адреси';

  @override
  String get debugBattery => 'Батарея';

  @override
  String get debugBatteryNone => 'не зчитано або від USB';

  @override
  String get debugInbox => 'Повідомлення у вхідних';

  @override
  String dbHz(int signal) {
    return '$signal дБ·Гц';
  }

  @override
  String get pairAgain => 'Створити пару знову';

  @override
  String get staysYourHome => 'Вузол і далі ваш дім.';

  @override
  String get forgetInBluetoothToo =>
      'Забудьте вузол і в налаштуваннях Bluetooth: телефон зберіг пару з ним.';

  @override
  String get settingsBackupAnnounce => 'Резервні слова: запишіть свої 12 слів';

  @override
  String get settingsPlaceHere => 'Використати місцезнаходження телефону';

  @override
  String get settingsDegreesPlease => 'Введіть широту й довготу в градусах';

  @override
  String get settingsNameHow => 'На вашій картці, щоб інші бачили';

  @override
  String get settingsDebugHow =>
      'Журнал зв\'язку з вузлом, для звіту про помилку';

  @override
  String get settingsThisNode => 'Цей вузол';

  @override
  String get settingsPublic => 'Публічний';

  @override
  String get settingsPublicHow =>
      'Будь-який телефон поруч може надсилати через нього повідомлення';

  @override
  String settingsPublicFailed(String error) {
    return 'Не вдалося змінити «Публічний»: $error';
  }

  @override
  String get settingsUnpair => 'Розірвати пару';

  @override
  String settingsUnpairTitle(String node) {
    return 'Розірвати пару з $node?';
  }

  @override
  String get settingsUnpairHow =>
      'Вузол і цей телефон забудуть один одного; повідомлення й контакти залишаться.';

  @override
  String get settingsUnpairLast =>
      'Коли не залишиться жодного телефону, вузол стане публічним.';

  @override
  String get settingsUnpairOthers =>
      'Телефон і далі спарений з іншими вашими вузлами.';

  @override
  String get settingsUnpaired => 'Пару розірвано.';

  @override
  String get settingsUnpairedPublic => 'Пару розірвано. Вузол тепер публічний.';

  @override
  String settingsUnpairFailed(String error) {
    return 'Не вдалося розірвати пару: $error';
  }

  @override
  String get settingsPhonesPaired => 'Телефони, спарені з цим вузлом';

  @override
  String get settingsPhonesHelp =>
      'Створити пару за кодом на екрані вузла можуть до восьми телефонів, і кожен може змінювати його налаштування: видаляйте телефон, якого ви не знаєте. Власник, спершу той, хто першим зробив вузол своїм домом, вирішує, хто ще має тут дім, навіть здалеку.';

  @override
  String get settingsPhonesFull =>
      'Місць немає: видаліть один телефон, щоб інший міг створити пару.';

  @override
  String get settingsPhonesHome => 'Телефони, що мають тут дім';

  @override
  String get settingsNoOwner => 'У цього вузла немає власника';

  @override
  String get settingsBecomeOwner => 'Стати власником';

  @override
  String get settingsBattery => 'Батарея';

  @override
  String get settingsBatteryExempt =>
      'bark може працювати з вимкненим екраном.';

  @override
  String get settingsBatteryNotExempt =>
      'Коли екран вимкнено, Android може за кілька годин розірвати зв\'язок застосунку з вузлом.';

  @override
  String get settingsLetRun => 'Дозволити bark працювати';

  @override
  String get settingsBackup => 'Резервні слова';

  @override
  String get settingsBackedUp =>
      'Ваші 12 слів повернуть вашу особу на іншому телефоні.';

  @override
  String get settingsNotBackedUp =>
      'Запишіть свої 12 слів: якщо ви втратите телефон без них, то втратите й свою особу.';

  @override
  String get settingsShowWords => 'Показати мої слова';

  @override
  String get settingsRestore => 'Відновити зі слів';

  @override
  String get settingsMyWords => 'Мої 12 слів';

  @override
  String get settingsWroteThem => 'Записано';

  @override
  String get settingsRestoreTitle => 'Відновити зі слів?';

  @override
  String get settingsRestoreHow =>
      'Цей телефон отримає особу, записану в словах. Контакти зможуть писати на нього, лише коли отримають його картку.';

  @override
  String get restore => 'Відновити';

  @override
  String get settingsYourWords => 'Ваші 12 слів';

  @override
  String get settingsNotWords => 'Це не 12 резервних слів';

  @override
  String get restoredIdentity => 'Особу відновлено';

  @override
  String get settingsPlace => 'Місце';

  @override
  String get settingsNoPlace => 'Місце вузла ще не задано.';

  @override
  String settingsPlaceByPerson(String address) {
    return 'Задано вручну: $address.';
  }

  @override
  String settingsPlaceByGps(String address) {
    return 'З GPS вузла: $address.';
  }

  @override
  String settingsPlaceAnchors(String address) {
    return 'Як у якоря: $address.';
  }

  @override
  String get settingsPlaceHow =>
      'Для вузла в приміщенні, куди не сягає GPS. Діє замість GPS, доки його не очистять.';

  @override
  String get settingsLatitude => 'Широта';

  @override
  String get settingsLongitude => 'Довгота';

  @override
  String get settingsPlaceSetButton => 'Задати';

  @override
  String get settingsPlaceClear => 'Очистити';

  @override
  String get settingsNotifications => 'Сповіщення';

  @override
  String get settingsNotificationsWhy =>
      'bark сповіщає вас про нові повідомлення. Далі запитає Android.';

  @override
  String settingsPairingFailed(String error) {
    return 'Не вдалося створити пару: $error';
  }

  @override
  String settingsConnectingFailed(String error) {
    return 'Не вдалося підключитися: $error';
  }

  @override
  String get settingsNotPaired => 'Пару не створено';

  @override
  String get settingsNotOurs => 'Цей вузол більше не ваш';

  @override
  String settingsNotOursHow(String node) {
    return '$node більше не знає цього телефону. Створіть пару знову за кодом на його екрані.';
  }

  @override
  String get nodeConnecting => 'Підключення…';

  @override
  String get settingsStillBusy =>
      'Ще виконується попередня дія. Зачекайте трохи.';

  @override
  String get nodeTypeCode => 'Введіть код з екрана вузла';

  @override
  String get nodePairedConnecting => 'Пару створено, підключення…';

  @override
  String get node => 'Вузол';

  @override
  String get nodeDisconnect => 'Відключитися';

  @override
  String get nodeStopLooking => 'Припинити пошук';

  @override
  String get nodeScan => 'Шукати';

  @override
  String get nodeStopScan => 'Зупинити';

  @override
  String nodeScanFailed(String error) {
    return 'Не вдалося виконати пошук: $error';
  }

  @override
  String get nodeNoneFound => 'Поблизу не знайдено жодного вузла.';

  @override
  String get nodeNoneFoundHow => 'Увімкніть вузол або підійдіть ближче.';

  @override
  String get nodePairedWith => 'Спарені вузли';

  @override
  String get nodeForget => 'Забути';

  @override
  String nodeLostTitle(String node) {
    return '$node не знає цього телефону';
  }

  @override
  String get nodeLostHelp =>
      'Хтось зі спарених із ним телефонів видалив цей телефон, вузол утратив пам\'ять, або ви перейшли сюди з іншого телефону. «Створити пару знову» створює нову пару за кодом на його екрані, поки вузол поруч; «Забути» прибирає вузол із цього списку.';

  @override
  String get nodeConnected => 'Підключено';

  @override
  String get nodeHomeConnected => 'Ваш дім, підключено';

  @override
  String get nodeLost => 'Не знає цього телефону';

  @override
  String get nodeHomeLost => 'Ваш дім, не знає цього телефону';

  @override
  String get nodeUnserved =>
      'Поки не можна використати. Натисніть, щоб спробувати знову';

  @override
  String get nodeHomeUnserved =>
      'Ваш дім, поки не можна використати. Натисніть, щоб спробувати знову';

  @override
  String get nodeAway => 'Не поруч';

  @override
  String get nodeHomeAway => 'Ваш дім, не поруч';

  @override
  String get nodeWeak => 'Тут сигнал заслабкий';

  @override
  String get nodeHomeWeak => 'Ваш дім, тут сигнал заслабкий';

  @override
  String get nodeNotLooking => 'Пошук вимкнено. Натисніть, щоб підключитися';

  @override
  String get nodeHomeNotLooking =>
      'Ваш дім, пошук вимкнено. Натисніть, щоб підключитися';

  @override
  String get nodeYourHome => 'Ваш дім';

  @override
  String get nodeFoundPublic => 'публічний';

  @override
  String get nodeFoundUnserved => 'поки не можна використати';

  @override
  String get nodePair => 'Створити пару';

  @override
  String nodePairTitle(String node) {
    return 'Створити пару з $node?';
  }

  @override
  String get nodePairHow =>
      'Тоді ви зможете змінювати його налаштування й оновлювати його. Введіть код з його екрана.';

  @override
  String nodeForgetTitle(String node) {
    return 'Забути $node?';
  }

  @override
  String get nodeForgetHow => 'Цей телефон більше не показуватиме його.';

  @override
  String get nodeForgotten => 'Забуто.';

  @override
  String get nodeForgetLater =>
      'Телефон видалить свою пару з вузлом, коли знову його почує, або ж забудьте вузол у налаштуваннях Bluetooth зараз.';

  @override
  String nodeForgetFailed(String error) {
    return 'Не вдалося забути вузол: $error';
  }

  @override
  String get peopleMakeOwner => 'Зробити власником';

  @override
  String get peopleThisPhone => 'цей телефон';

  @override
  String get peopleYou => 'ви';

  @override
  String get peopleOwner => 'власник';

  @override
  String get peoplePairedToo => 'також спарений';

  @override
  String get peopleHomeToo => 'також має тут дім';

  @override
  String get peopleLinked => 'зараз на зв\'язку';

  @override
  String peopleSeen(String when) {
    return 'на зв\'язку $when';
  }

  @override
  String get peopleNeverSeen => 'ще не був на зв\'язку';

  @override
  String get peopleChoices => 'Дії';

  @override
  String get peopleNoName => 'Телефон без імені';

  @override
  String peopleRemovePhoneAndHome(String name) {
    return 'Видалити телефон «$name» разом із домом?';
  }

  @override
  String get peopleRemoveUnnamedAndHome =>
      'Видалити телефон без імені разом із домом?';

  @override
  String peopleRemovePhone(String name) {
    return 'Видалити телефон «$name»?';
  }

  @override
  String get peopleRemoveUnnamed => 'Видалити телефон без імені?';

  @override
  String get peopleRemoveThisHome => 'Видалити цей дім?';

  @override
  String peoplePhoneGoes(String name) {
    return 'Телефон «$name» більше не зможе користуватися вузлом, якщо не створить пару знову.';
  }

  @override
  String get peopleUnnamedGoes =>
      'Телефон без імені більше не зможе користуватися вузлом, якщо не створить пару знову.';

  @override
  String get peopleNodeStopsMail =>
      'Вузол більше не зберігатиме пошту цієї людини.';

  @override
  String peopleRemoveHome(String name) {
    return 'Видалити дім «$name»?';
  }

  @override
  String get peopleRemoveTheirHome => 'Видалити дім цієї людини?';

  @override
  String get peopleHomeStopsMail =>
      'Ваш дім більше не зберігатиме пошту цієї людини.';

  @override
  String peopleMakeOwnerTitle(String name) {
    return 'Зробити «$name» власником?';
  }

  @override
  String get peopleMakeThemOwner => 'Призначити цю людину власником?';

  @override
  String get peopleOwnerChooses => 'Власник вирішує, хто має тут дім.';

  @override
  String get peopleOwnerChoosesNotYou =>
      'Власник вирішує, хто має тут дім. Ви більше не зможете.';

  @override
  String get peopleTypeCodeNext => 'Потім введіть код, який покаже вузол.';

  @override
  String get peopleShowCode => 'Показати код';

  @override
  String get peopleGone => 'Уже видалено.';

  @override
  String peopleCodeFailed(String error) {
    return 'Не вдалося отримати код від вузла: $error';
  }

  @override
  String get peopleRemoved => 'Видалено';

  @override
  String peopleIsOwner(String name) {
    return 'Тепер власник: $name';
  }

  @override
  String get peopleThemOwner => 'Власника змінено';

  @override
  String get peopleNotChanged => 'Не змінено';

  @override
  String get peopleNotRemoved => 'Не видалено';

  @override
  String get peopleWrongCode =>
      'Неправильний код або запізно. Кожен код діє лише раз.';

  @override
  String get peopleNewCode => 'Новий код';

  @override
  String peopleItFailed(String error) {
    return 'Не вдалося: $error';
  }

  @override
  String get peopleCodeTitle => 'Код на вузлі';

  @override
  String peopleCodeHow(String word) {
    return 'Введіть шість цифр під $word на екрані вузла протягом 30 с.';
  }

  @override
  String get peopleCode => 'Код';

  @override
  String linkNeedsFirmware(String node) {
    return '$node потребує новішої прошивки. Оновіть вузол.';
  }

  @override
  String linkNeedsApp(String node) {
    return '$node потребує новішого застосунку. Оновіть застосунок.';
  }

  @override
  String get linkMalformed =>
      'застосунок і вузол не розуміють одне одного; оновіть обидва';

  @override
  String get linkRefusedHeader =>
      'файл не є прошивкою, яку може прочитати цей вузол';

  @override
  String get linkRefusedVersion =>
      'прошивка не новіша за версію, на якій працює вузол';

  @override
  String get linkRefusedBusy =>
      'на вузлі вже чекає нова прошивка: спершу перезапустіть його';

  @override
  String get linkRefusedIncomplete => 'вузол отримав не всі байти прошивки';

  @override
  String get linkRefusedHash =>
      'байти на вузлі не збігаються з прошивкою; надішліть її знову';

  @override
  String get linkRefusedBattery =>
      'у вузла низький заряд батареї; він зберігає прошивку й продовжить, коли його підключать до USB або зарядять';

  @override
  String get linkRefusedFlash => 'збій флешпам\'яті вузла';

  @override
  String get linkRefusedSignature =>
      'цю прошивку не підписано для цього вузла; візьміть прошивку з випуску';

  @override
  String get linkAttError => 'вузол цього не прийняв; спробуйте ще раз';

  @override
  String linkNotOurs(String node) {
    return '$node більше не знає цього телефону';
  }

  @override
  String linkBondKept(String node) {
    return 'Телефон зберіг стару пару з $node, тож не може користуватися вузлом. Забудьте вузол у налаштуваннях Bluetooth.';
  }

  @override
  String linkEnded(String node) {
    return 'Зв\'язок із $node обірвався. Спробуйте знову ближче до вузла';
  }

  @override
  String linkNotPaired(String full) {
    return 'Пару не створено: скасовано, неправильний код або на вузлі немає місць (на його екрані $full)';
  }

  @override
  String linkNotSeen(String node) {
    return '$node не знайдено: підійдіть ближче й спробуйте знову';
  }

  @override
  String get linkImageTooShort => 'файл закороткий';

  @override
  String get linkImageNotOne => 'це не файл прошивки вузла';

  @override
  String get linkImageFormat => 'невідомий формат файлу';

  @override
  String get linkImageLength => 'довжина файлу не збігається із заголовком';

  @override
  String get linkImageHash => 'контрольна сума файлу не збігається';

  @override
  String get fullNode =>
      'На цьому вузлі немає місць: з ним спарено вісім телефонів.';

  @override
  String get homeNone => 'Немає: ваша картка тимчасова.';

  @override
  String homeAt(String node) {
    return 'Вузол $node.';
  }

  @override
  String get homeNoPlace =>
      'Цей вузол ще не має місця, тож не може бути домом.';

  @override
  String get homeNoPlaceSetIt =>
      'Цей вузол ще не має місця, тож не може бути домом. Задайте місце в розділі «Цей вузол».';

  @override
  String get homeNeedsPower =>
      'Дім повинен мати постійне живлення й стояти на одному місці.';

  @override
  String get homeNeedsFlash => 'Для дому потрібна справна мікросхема пам\'яті.';

  @override
  String get homeKeyGone =>
      'Ваш дім більше не зберігає вашу пошту. Зробіть вузол знову своїм домом або виберіть інший.';

  @override
  String get homeSilent => 'Ваш дім не відповідає вже пів години.';

  @override
  String get homeHoldsOtherKey =>
      'Цей вузол зберігає пошту для цього телефону, але не є вашим домом.';

  @override
  String get homeOthers => 'Цей вузол — чужий дім.';

  @override
  String get homeRemove => 'Видалити дім';

  @override
  String get homeForgetMe => 'Забути мене тут';

  @override
  String get homeUseExisting => 'Використати мій наявний дім';

  @override
  String homeNoAnswer(String node) {
    return 'Вузол $node не відповів. Нічого не змінилося.';
  }

  @override
  String homeNoPath(String node) {
    return 'Шляху до вузла $node не знайдено. Нічого не змінилося.';
  }

  @override
  String get mailboxFetchNoPath => 'Шляху до вашого дому не знайдено';

  @override
  String homeAsking(String node) {
    return 'Запитуємо пошту у вузла $node…';
  }

  @override
  String homeAskWaits(String node) {
    return 'Чекаємо на вузол, щоб запитати пошту у вузла $node';
  }

  @override
  String get homeCommandWaits =>
      'Ваш запит чекає на вузол, потім його буде надіслано до вашого дому';

  @override
  String homeLeaving(String node) {
    return 'Ви залишаєте вузол $node: він надішле вам пошту, а потім забуде вас.';
  }

  @override
  String get homePeople => 'Люди, що мають тут дім';

  @override
  String get homeYouOwner => 'Ви власник цього дому.';

  @override
  String get homeShowThem => 'Показати список';

  @override
  String get askAgain => 'Запитати знову';

  @override
  String homeAskFailed(String error) {
    return 'Не вдалося запитати: $error';
  }

  @override
  String homeSetFailed(String error) {
    return 'Не вдалося змінити дім: $error';
  }

  @override
  String get homeRemoveTitle => 'Видалити дім?';

  @override
  String get homeSetTitle => 'Зробити цей вузол домом?';

  @override
  String get homePairFirst =>
      'Спершу створіть пару: введіть код з екрана вузла.';

  @override
  String get homeCardWaits =>
      'Ваша картка не зміниться, але її остання зміна ще чекає на «Надіслати мою картку».';

  @override
  String get homeCardSame => 'Ваша картка не зміниться.';

  @override
  String get homeCardChanges => 'Ваша картка зміниться.';

  @override
  String homeCardGoes(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: 'Вашу нову картку отримають $count ваших контактів.',
      many: 'Вашу нову картку отримають $count ваших контактів.',
      few: 'Вашу нову картку отримають $count ваші контакти.',
      one: 'Вашу нову картку отримає $count ваш контакт.',
    );
    return '$_temp0';
  }

  @override
  String get homeSet => 'Зробити домом';

  @override
  String get homeHelp =>
      'Ваш дім — це вузол із живленням, що стоїть на одному місці: він зберігає повідомлення для вас, поки вас немає поруч, ваша картка містить його адресу, а пошта з нього сама приходить на вузол, яким ви користуєтеся, приблизно за десять хвилин після того, як ви десь зупинилися. Без дому ваша картка тимчасова: вона вказує на вузол, яким ви користуєтеся зараз або користувалися востаннє, а той зберігає вашу пошту, лише поки ви до нього повертаєтеся. Після відновлення з ваших 12 слів «Використати мій наявний дім» знову знаходить ваш дім за його адресою.';

  @override
  String get homePeopleHelp =>
      'Як власник ви вирішуєте, хто має тут дім, хоч би де ви були: дайте контакту дім тут через меню розмови з ним, видаліть чийсь дім або зробіть власником когось іншого.\n\nКожна така дія йде до вашого дому разом із запитом пошти, а відповідь приходить разом із поштою.';

  @override
  String get homeAddressTitle => 'Адреса вашого дому';

  @override
  String get homeAddressHow =>
      '26 шістнадцяткових цифр адреси або ваша картка, де вона вказана.';

  @override
  String get homeAddressLabel => 'Адреса або картка';

  @override
  String get homeCardNoHome => 'У цій картці не вказано дому';

  @override
  String get homeNotAddress => 'Це не адреса й не картка';

  @override
  String get homeScanCard => 'Сканувати картку';

  @override
  String get homeAskIt => 'Запитати вузол';

  @override
  String get mailboxFetchQueued => 'Чекаємо на вузол, щоб запитати ваш дім';

  @override
  String get mailboxAtHome => 'Удома пошта приходить сама';

  @override
  String get mailboxStillWaiting => 'Ще чекаємо на відповідь';

  @override
  String get mailboxNoPlace =>
      'Цей вузол ще не має місця, тож пошта не зможе сюди повернутися';

  @override
  String get mailboxFetching => 'Запитуємо пошту у вашого дому';

  @override
  String get mailboxNotConnected => 'Немає підключення до вузла';

  @override
  String get mailboxRefused => 'Вузол відмовив. Нічого не змінилося.';

  @override
  String get mailboxIsHome => 'Цей вузол тепер ваш дім';

  @override
  String get mailboxIsHomeLeft =>
      'Цей вузол тепер ваш дім. Старий дім надішле вам пошту, а потім забуде вас.';

  @override
  String get mailboxNoHome => 'Дому немає';

  @override
  String get mailboxRefusedStillHome =>
      'Вузол відмовив і лишається вашим домом.';

  @override
  String get mailboxHomeRemoved => 'Дім видалено';

  @override
  String get mailboxHomeRemovedLeft =>
      'Дім видалено. Старий дім надішле вам пошту, а потім забуде вас.';

  @override
  String get mailboxNoGift => 'Немає дому, який можна прийняти';

  @override
  String mailboxNodeIsHome(String node) {
    return 'Вузол $node тепер ваш дім';
  }

  @override
  String mailboxNodeIsHomeLeft(String node) {
    return 'Вузол $node тепер ваш дім. Старий дім надішле вам пошту, а потім забуде вас.';
  }

  @override
  String get mailboxHasHome => 'У вас уже є дім';

  @override
  String mailboxAsking(String node) {
    return 'Запитуємо пошту у вузла $node';
  }

  @override
  String mailboxKeepsNot(String node) {
    return 'Вузол $node не зберігає вашу пошту. Нічого не змінилося.';
  }

  @override
  String get mailboxHomeGone =>
      'Ваш дім більше не зберігає вашу пошту. Виберіть новий дім у Налаштуваннях.';

  @override
  String get mailboxRefusedStillKeeps =>
      'Вузол відмовив і далі зберігає вашу пошту.';

  @override
  String get mailboxForgotYou => 'Вузол забув вас';

  @override
  String get mailboxNotPaired =>
      'Пару не створено, тож вузол не став вашим домом';

  @override
  String get mailboxNeedsPower =>
      'Пару створено, але дім повинен мати постійне живлення й стояти на одному місці';

  @override
  String get mailboxNoHomeNode => 'Немає домашнього вузла';

  @override
  String get mailboxSentHome =>
      'Надіслано до вашого дому; відповідь прийде разом із поштою';

  @override
  String get mailboxNotAtHome => 'Телефон не підключено до вашого дому';

  @override
  String get mailboxYouOwner => 'Тепер ви власник';

  @override
  String get mailboxNotTaken => 'Вузол не зробив вас власником';

  @override
  String get mailboxOnlyOwner => 'Ділитися домом може лише його власник';

  @override
  String get mailboxNotOwner => 'Ваш дім каже, що ви не його власник';

  @override
  String mailboxShared(String name) {
    return 'Контакт $name тепер має дім на вашому домашньому вузлі й дізнається про це';
  }

  @override
  String get mailboxHomeFull =>
      'У вашому домі немає місць: там уже вісім людей';

  @override
  String get mailboxRemoved => 'Видалено з вашого дому';

  @override
  String get mailboxNewOwner => 'Ваш дім має нового власника';

  @override
  String mailboxIsOwner(String name) {
    return 'Тепер власник вашого дому: $name';
  }

  @override
  String get mailboxGone => 'Уже видалено';

  @override
  String get placeDenied => 'Немає дозволу на доступ до місцезнаходження';

  @override
  String get placeNone => 'Не вдалося визначити, де цей телефон';

  @override
  String get placeDeniedForever =>
      'bark не має дозволу на місцезнаходження. Дозвольте його в налаштуваннях телефону.';

  @override
  String get placeOpenSettings => 'Налаштування';

  @override
  String version(int version) {
    return 'Версія $version';
  }

  @override
  String get sendToNode => 'Надіслати на вузол';

  @override
  String installInstalling(String node, int version) {
    return 'Вузол $node встановлює версію $version і повернеться приблизно за хвилину';
  }

  @override
  String installInstallingLate(String node, int version) {
    return 'Вузол $node встановлює версію $version і ще не повернувся';
  }

  @override
  String installSentHelp(String node, int version) {
    return 'Вузол $node приблизно на хвилину перезапускається з версією $version, яку надіслав цей телефон. Телефон чекає на вузол і сам підключиться знову.';
  }

  @override
  String installMeshHelp(String node, int version) {
    return 'Вузол $node отримав версію $version від вузлів довкола. Невдовзі він перезапуститься приблизно на хвилину. Телефон сам підключиться знову.';
  }

  @override
  String get updateTitle => 'Оновити прошивку';

  @override
  String get updateNotConnected => 'Немає підключення до вузла.';

  @override
  String updateRuns(String node, int version) {
    return '$node працює на версії $version.';
  }

  @override
  String updateRunsSince(String node, int version, int from, String ago) {
    return '$node працює на версії $version; $ago оновлено з версії $from.';
  }

  @override
  String get updatesInstall => 'Встановити';

  @override
  String get debugCopyLog => 'Копіювати журнал';

  @override
  String get debugLogCopied => 'Журнал скопійовано';

  @override
  String get updateLatest => 'Завантажити останній випуск';

  @override
  String get updatePickFile => 'Вибрати файл';

  @override
  String get updatePickedFile => 'вибраний файл';

  @override
  String get updateNoFile => 'файл не вибрано';

  @override
  String get updateDownloadFailed =>
      'не вдалося завантажити файл: перевірте підключення до інтернету';

  @override
  String updateNoFirmware(String error) {
    return 'Не вдалося отримати прошивку: $error';
  }

  @override
  String get updateHearsNoOne => 'Вузол нікого не чує';

  @override
  String updateHearsNoOneWarning(int version) {
    return 'Після оновлення до версії $version вузол не чує нікого іншого.';
  }

  @override
  String updateHearsNoOneHelp(String file) {
    return 'Нова прошивка могла вивести з ладу радіо. Щоб повернутися, двічі натисніть на вузлі кнопку скидання, а тоді скопіюйте на нього через USB файл $file з випуску, на якому він працював раніше. Телефон не може надіслати старішу версію.';
  }

  @override
  String get updateNoRelease => 'Поки не відомо жодного випуску.';

  @override
  String updateReleaseNoFirmware(int release) {
    return 'Випуск $release не містить прошивки для вузлів.';
  }

  @override
  String updateRunsLatest(int version) {
    return 'Вузол уже працює на прошивці останнього випуску, версії $version.';
  }

  @override
  String updateRunsNewer(int version) {
    return 'Вузол працює на новішій версії, ніж прошивка останнього випуску, $version.';
  }

  @override
  String updateImage(String source, int kib) {
    return '$source, $kib КіБ';
  }

  @override
  String updateImageNotNewer(String source, int kib) {
    return '$source, $kib КіБ: не новіша за прошивку вузла';
  }

  @override
  String updateOnNode(int held, int total) {
    return '$held з $total КіБ на вузлі';
  }

  @override
  String get updateSending => 'Надсилання…';

  @override
  String get updateChecking => 'Вузол перевіряє прошивку…';

  @override
  String get updateGoOn => 'Продовжити';

  @override
  String get updateTryAgain => 'Спробувати знову';

  @override
  String updateReboot(int version) {
    return 'Перезапустити з версією $version';
  }

  @override
  String get updateStalled => 'Вузол не приймає жодної частини';

  @override
  String get updatePaused =>
      'Зв\'язок обірвався; оновлення продовжиться, коли вузол повернеться';

  @override
  String updateHolds(int version) {
    return 'Вузол отримав версію $version';
  }

  @override
  String get updateDisplaced =>
      'Інший телефон почав оновлювати вузол, тож це оновлення зупинилося. Спробуйте пізніше.';

  @override
  String updateChecked(int version) {
    return 'Вузол перевірив версію $version';
  }

  @override
  String updateCommitFailed(String error) {
    return 'Не вдалося запустити перевірку прошивки: $error';
  }

  @override
  String updateStopped(String error) {
    return 'Оновлення зупинилося: $error';
  }

  @override
  String updateRefused(String reason) {
    return 'Вузол відмовив: $reason';
  }

  @override
  String get updateRefusedNoReason => 'Вузол відмовив, не пояснивши чому';

  @override
  String get updateRestarts =>
      'Вузол перезапускається, це триває приблизно хвилину';

  @override
  String get updateNotBack => 'Вузол не повернувся; можливо, його немає поруч';

  @override
  String updateRebootFailed(String error) {
    return 'Не вдалося перезапустити вузол: $error';
  }

  @override
  String updateOtherNode(String node) {
    return 'телефон підключено до іншого вузла, не до $node';
  }

  @override
  String get updatePairedOnly =>
      'оновити вузол може лише спарений із ним телефон';

  @override
  String updateDidNotStart(int version, int running) {
    return 'Версія $version не запустилася; вузол знову працює на версії $running';
  }

  @override
  String get updatesHeading => 'Оновлення';

  @override
  String get updatesCheck => 'Перевірити оновлення';

  @override
  String get updatesUnreached => 'Не вдалося отримати список випусків';

  @override
  String get updatesApp => 'Застосунок';

  @override
  String get updatesDevBuild => 'Збірка для розробки';

  @override
  String updatesAppOut(int version, int latest) {
    return 'Версія $version; вийшла $latest';
  }

  @override
  String updatesAppDownloading(int version, int latest) {
    return 'Версія $version; завантажується $latest…';
  }

  @override
  String updatesAppDownloadingPercent(int version, int latest, int percent) {
    return 'Версія $version; завантажується $latest… $percent%';
  }

  @override
  String updatesAppReady(int version, int latest) {
    return 'Версія $version; версію $latest завантажено';
  }

  @override
  String updatesAppFailed(int version, int latest) {
    return 'Версія $version; не вдалося завантажити $latest';
  }

  @override
  String updatesAppNotStarted(int version, int latest) {
    return 'Версія $version; версію $latest завантажено, але встановлення не відкрилося';
  }

  @override
  String get updatesNodeNewer =>
      'Оновіть застосунок, щоб користуватися новими можливостями вузла';

  @override
  String get updatesNodeFirmware => 'Прошивка вузла';

  @override
  String get nodeNotConnected => 'Не підключено';

  @override
  String get updatesGuest =>
      'Оновлювати вузол можуть лише спарені з ним телефони';

  @override
  String updatesFirmwareOut(int version, int latest) {
    return 'Версія $version; вийшла $latest';
  }

  @override
  String releaseLine(String app, String node) {
    return '$app; $node';
  }

  @override
  String get releaseAppDev => 'Застосунок — збірка для розробки';

  @override
  String releaseAppOut(int version) {
    return 'Вийшла версія застосунку $version: встановіть її нижче';
  }

  @override
  String releaseAppUpToDate(int version) {
    return 'Застосунок останньої версії ($version)';
  }

  @override
  String get releaseNoNode => 'немає підключеного вузла';

  @override
  String get releaseNotYours => 'ви не можете оновити цей вузол';

  @override
  String get releaseFirmwareDev => 'прошивка вузла — збірка для розробки';

  @override
  String releaseNoneCarried(int version) {
    return 'вузол працює на версії $version; випуск не містить прошивки';
  }

  @override
  String releaseFirmwareOut(int version) {
    return 'вийшла прошивка вузла $version: надішліть її нижче';
  }

  @override
  String releaseFirmwareUpToDate(int version) {
    return 'прошивка вузла $version остання';
  }

  @override
  String get identityHelp =>
      'Файл містить вашу особу, ім\'я, дім, контакти й вузли, з якими ви створили пару, а також ваші повідомлення, якщо ви поставите позначку; ваш пароль захищає файл, і без нього ніхто його не відкриє, навіть ви. На новому телефоні натисніть «Відновити з файлу», а потім знову створіть пару зі своїми вузлами. Користуйтеся лише одним телефоном водночас: кожен із двох телефонів з однією особою забирав би пошту, якої інший ніколи не побачить.';

  @override
  String get identitySaveHow =>
      'Збережіть її у файл, щоб перейти на новий телефон.';

  @override
  String get identitySave => 'Зберегти у файл';

  @override
  String get identityRestore => 'Відновити з файлу';

  @override
  String get identitySaveTitle => 'Зберегти мою особу';

  @override
  String get identitySaved => 'Збережено';

  @override
  String get identityNotSaved => 'Не збережено';

  @override
  String identitySaveFailed(String error) {
    return 'Не вдалося зберегти: $error';
  }

  @override
  String identityNoStream(String uri) {
    return 'не вдалося записати в $uri';
  }

  @override
  String get identitySaveBusy => 'збереження вже триває';

  @override
  String get identityRestoreTitle => 'Відновити з файлу?';

  @override
  String get identityRestoreHow =>
      'Це замінить особу, контакти й повідомлення на цьому телефоні.';

  @override
  String get identityChooseFile => 'Вибрати файл';

  @override
  String identityOpenFailed(String error) {
    return 'Не вдалося відкрити файл: $error';
  }

  @override
  String get identityPasswordTitle => 'Пароль файлу';

  @override
  String get identityRestoredPairAgain =>
      'Особу відновлено. Знову створіть пару зі своїми вузлами.';

  @override
  String identityRefused(String reason) {
    return '$reason Нічого не змінилося.';
  }

  @override
  String get identityNotFile => 'Це не файл особи bark.';

  @override
  String get identityOtherLayout => 'Цей файл з іншої версії застосунку.';

  @override
  String get identityWrongPassword =>
      'Неправильний пароль або файл пошкоджено.';

  @override
  String get identityPassword => 'Пароль';

  @override
  String get identityPasswordAgain => 'Повторіть пароль';

  @override
  String get identityNotSame => 'Паролі не збігаються';

  @override
  String get identityAddMessages => 'Додати мої повідомлення';

  @override
  String get identityOnePhone =>
      'Використовуйте особу лише на одному телефоні водночас.';
}
