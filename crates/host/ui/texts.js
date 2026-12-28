// What to read when recording. One casual sentence is what most people say in
// the few seconds the model reads; the second is for those who read faster.
// The model learns from the sound only, so the exact words do not matter.
const TEXTS = {
  he: ["עברית", [
    ["היי, זה אני, רוצים להיפגש ביום חמישי בסביבות שבע?",
     "אני אביא משהו טעים, יהיה כיף!"],
    ["לא תאמינו, יצאתי לקנות לחם וחלב ופתאום ירד גשם חזק!",
     "איפה המטריה שלי? כמובן שבבית."],
    ["שלום! איך היה הטיול בצפון, עליתם להר וראיתם את הנוף?",
     "ספרו לי הכול כשתחזרו, בסדר?"],
  ]],
  en: ["English", [
    ["Hey, it's me, would you like to meet on Thursday around five?",
     "Bring the photos, they're really beautiful!"],
    ["You won't believe it, I went out for bread and milk and it poured!",
     "Where was my umbrella? At home, of course."],
    ["Hi there! How was the trip up north, did you climb the mountain?",
     "Tell me everything when you're back, okay?"],
  ]],
  de: ["Deutsch", [
    ["Hallo, ich bin's, wollen wir uns am Donnerstag gegen fünf treffen?",
     "Bring die Fotos mit, die sind wirklich schön!"],
    ["Stell dir vor, ich wollte nur Brot und Milch holen, und dann goss es!",
     "Wo war mein Schirm? Natürlich zu Hause."],
    ["Na, wie war die Reise in den Norden, seid ihr auf den Berg gestiegen?",
     "Erzähl mir alles, wenn du zurück bist, ja?"],
  ]],
  es: ["Español", [
    ["¡Hola, soy yo! ¿Quieres que nos veamos el jueves sobre las cinco?",
     "Trae las fotos, que son muy bonitas."],
    ["¡No te lo vas a creer, salí a por pan y leche y empezó a llover!",
     "¿Y el paraguas? En casa, claro."],
    ["¡Buenas! ¿Qué tal el viaje al norte, subisteis a la montaña?",
     "Cuéntamelo todo cuando vuelvas, ¿vale?"],
  ]],
  it: ["Italiano", [
    ["Ciao, sono io, ti va di vederci giovedì verso le cinque?",
     "Porta le foto, sono davvero bellissime!"],
    ["Non ci crederai, sono uscito per il pane e il latte ed è venuto il diluvio!",
     "L'ombrello? A casa, ovvio."],
    ["Ehi! Com'è andato il viaggio al nord, siete saliti in montagna?",
     "Raccontami tutto quando torni, va bene?"],
  ]],
  ru: ["Русский", [
    ["Привет, это я, давай встретимся в четверг около пяти?",
     "Захвати фотографии, они очень красивые!"],
    ["Представляешь, я вышел за хлебом и молоком, и вдруг хлынул дождь!",
     "А где мой зонт? Конечно, дома."],
    ["Здравствуй! Как поездка на север, вы поднимались на гору?",
     "Расскажешь всё, когда вернёшься, хорошо?"],
  ]],
};
