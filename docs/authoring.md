# Skriva och redigera en manual

Klicka på jordgloben i verktygsfältet och välj **Svenska**. Under **Utseende**
kan du välja **System**, **Ljust** eller **Mörkt**. Med **System** följer
programmet datorns inställning. Sidan du skriver på är alltid ljus.
Programmet kommer ihåg dina val. Språket i själva manualen ändras inte.

Arbeta i **Formaterad text**. Klicka där du vill skriva eller markera text
som du vill formatera. När du klickar i en lista, en tabell eller på en
bild visas verktygen för den under **Egenskaper**. Under **Disposition**
finns rubrikerna och, under varje rubrik, dess stycken, listor, tabeller,
bilder och andra block. Klicka på en del för att hoppa till den. Då visas
verktygen för den under **Egenskaper**. Välj **Bara rubriker** om dokumentet
är långt. Dra i panelens kanter för att ändra storleken. Välj **Visa eller
dölj sidopanelen** om du behöver mer plats.

Med tangentbordet når du verktygsfältet med **Alt+F10**. Gå till en meny
med **Tabb**. Välj ett kommando med piltangenterna och tryck på **Retur**.
Tryck på **Esc** för att stänga menyn.

## Öppna ett projekt

Ett projekt är en mapp med dina AsciiDoc-dokument och filerna de använder:
inkluderade filer, bilder och eventuellt publiceringsmallar. Välj den
översta mappen som rymmer allt som dokumentet hänvisar till.

När programmet startar ser du startskärmen. Där finns **Öppna mapp…**,
**Skapa projekt…** och **Öppna fil…**. Under knapparna finns listan
**Senaste projekt**. Första gången står det **Inga senaste projekt.**

- **Öppna mapp…** öppnar en befintlig projektmapp. Om mappen saknar
  `.asciidoc-editor.json` frågar startskärmen efter **Huvuddokument**.
  Välj dokumentet som ska öppnas först. Låt **Spara de här
  inställningarna i projektmappen** vara markerad om programmet ska spara
  valet i mappen. Avmarkera rutan om valet bara ska sparas på den här
  datorn. Klicka på **Öppna**.
- **Skapa projekt…** skapar ett nytt projekt. Skriv en **Projekttitel**,
  klicka på **Skapa** och välj mappen där projektet ska skapas. Programmet
  skapar en projektmapp med ett dokument som har titeln som rubrik.
- **Öppna fil…** öppnar en enskild fil utan projekt. Filen läggs inte till
  i **Senaste projekt**.

Första gången du öppnar en mapp i skrivbordsprogrammet frågar programmet om
du litar på projektet. Kontrollera mappen och klicka på **OK**. Programmet
frågar inte igen för den mappen. Dokumentet öppnas i ett eget fönster, och
projektet hamnar överst i **Senaste projekt**. Nästa gång klickar du på
projektets namn i listan.

Om en projektmapp har flyttats eller tagits bort visar skrivbordsprogrammet
**Ej tillgänglig** på raden. Välj **Leta upp…** och peka ut mappen där
projektet finns nu, eller välj **Ta bort från listan**. Inga filer tas bort.

- Välj **Arkiv → Öppna projekt…** i Windows, eller
  **AsciiDoc Editor → Öppna projekt…** på en Mac, för att visa startskärmen
  igen och byta projekt. När du stänger det sista projektfönstret visas
  startskärmen.
- Om du fick en projektkopia tillsammans med programmet öppnas den direkt
  när programmet startar.
- Klicka på projektnamnet i verktygsfältet för att öppna en annan fil i
  samma projekt.
- I webbläsaren rymmer en sida ett projekt. Ladda om sidan för att komma
  tillbaka till startskärmen.

Klicka på projektnamnet och välj **Bilder**. Du ser miniatyrer av bilderna
i den aktuella mappen och dess undermappar. Klicka på en miniatyr för att
se en större bild. Välj **Infoga bild** för att ange beskrivning och storlek
eller **Tillbaka till filer** för att fortsätta leta. Klicka på **Bilder**
igen för att visa dokument och mappar.

Skriv en del av filnamnet för att begränsa sökningen. Skriv `*.png` för att
hitta både `.png` och `.PNG` i mappen och alla undermappar. Du kan växla
mellan **Miniatyrer** och **Listvy** utan att sökningen försvinner.

## Skapa ett dokument

1. Välj **Nytt dokument**. Ange titel och författare. Kontrollera
   **Filnamn** och **Mapp i projektet**, välj en mall och klicka på
   **Skapa dokument**. Filen sparas i projektet. Nu kan du skriva i den
   tomma brödtexten.
2. Använd stilmenyn för att göra om ett stycke till en rubrik. Välj
   **Infoga → Lägg till avsnitt** eller **Disposition → Nytt avsnitt**
   för att lägga till ett avsnitt på översta nivån sist i dokumentet.
   Lämna adressen tom om du vill att programmet ska skapa den.
3. Öppna **Dokument → Dokumentinställningar**. Här kan du visa och placera
   innehållsförteckningen, välja pappersstorlek och ange revisionsuppgifter.
4. Välj **Spara i projektet**, eller tryck på **⌘S** eller **Ctrl+S**.
   Utan ett skrivbart projekt väljer du **Spara .adoc** för att hämta
   filen. Du kan öppna den igen med **Öppna fil**.

## Redigera avsnitt, listor och länkar

- **Avsnitt.** För pekaren över en rubrik och välj **Ta bort avsnitt**.
  Kontrollera vad som försvinner innan du bekräftar. Med **Ångra** får du
  tillbaka avsnittet.
- **Innehållsförteckning.** Förteckningen bygger på rubrikerna. Lägg till
  ett avsnitt på en nivå som ingår i förteckningen för att få en ny post.
  Klicka på pennan vid en post för att ändra rubriken eller adressen.
  Om du bara ändrar rubriken behålls adressen.
- **Listor.** Vill du lägga till en punkt mellan två andra? Klicka i den
  första och välj **Egenskaper → Infoga post efter**. Du kan också klicka
  i den andra och välja **Infoga post före**. Den nya punkten får samma
  indrag. Ändra punkttecken och numrering under **Listegenskaper**.
- **Länkar.** Markera några ord och välj **Infoga länk**. Klicka på en
  befintlig länk för att följa den. För att ändra länken för du pekaren
  över den och klickar på pennan. Du kan också sätta fokus på länken och
  trycka på **Alt+Retur**. Formuläret visar länktexten och målet.
- **Återkommande ord.** Med **Sök och ersätt…** kan du söka i hela
  dokumentet eller begränsa sökningen till en markering. När du klistrar
  in text och enkla listor behålls den formatering som programmet stöder.

## Infoga eller ändra en bild

Välj **Infoga bild**. Med **Välj projektbild…** länkar du till en bild i
projektet. Med **Välj bild…** väljer du en fil från datorn. Den kopieras
till mappen under **Spara i projektmapp**. Markera **Bädda in i dokumentet
i stället** om bilden ska ligga i själva AsciiDoc-filen. Flera filer på en
gång kopierar du med **Importera filer…** i projektets fillista.
Kontrollera bilden och placeringen. Beskriv bilden för den som använder
skärmläsare. Välj **Dekorativ bild** om texten intill redan förmedlar
all information i bilden.

- När du klistrar in en bild avgör markörens position var bilden hamnar.
  Släpper du en bild på ett stycke hamnar den efter stycket.
- I en lista hamnar bilden normalt efter hela listan. Klicka i en viss
  listpost och välj **Infoga bild i listpost…** om bilden hör till den.
- För pekaren över en bild och klicka på pennan. Under **Storlek, justering
  och bildtext** kan du ange mått för redigeringsytan, en separat bredd
  för PDF-filen, justering, bildtext och länk. Tryck på **Esc** för att
  avbryta ändringen.

## Återanvänd avsnitt och dokumentuppgifter

Ett avsnitt som används i flera manualer kan ligga i en egen fil. Välj
**Infoga → Inkludera fil…** för att lägga till filen i manualen. Välj
**Visa filreferenser** för att se vilka filer som ingår. Klicka på ett
filnamn för att öppna filen i en flik i redigeraren. Om filen redan är
öppen går du direkt till den fliken.

Håll pekaren över filnamnet för att visa verktygen. Pilen öppnar filen.
Med pennan kan du byta fil eller välja vilka delar som ska ingå.
Papperskorgen tar bort referensen från manualen. Filen finns kvar i
projektet. Välj **Ångra** om du vill lägga tillbaka referensen.

Knappen **Visa filreferenser** är markerad när filnamnen visas. Klicka på
manualens flik och tryck på knappen igen för att läsa hela manualen.
En punkt på fliken visar att du har osparade
ändringar. Klicka på **×** för att stänga en flik.

Ett **dokumentattribut** är ett namngivet värde, till exempel ett produktnamn.
I en separat fil kan det stå `{product}` eftersom värdet anges i manualen.
Öppna manualen för att se produktnamnet. Ändra värdet under **Dokument →
Dokumentattribut**. Vill du använda värdet i en mening väljer du **Infoga →
Infoga element i löptext… → Referens till dokumentattribut** och anger
`product` utan klamrar.

## Spara ändringar

| Vad har du ändrat? | Välj | Vad händer? |
| --- | --- | --- |
| Manualen eller en fil på en egen flik | **Spara i projektet** | Programmet uppdaterar filen på den fliken. |
| Ett inkluderat avsnitt direkt i manualen | **Spara ändringar i inkluderade filer** | Programmet uppdaterar avsnittets fil. Ändringen syns även i andra manualer som inkluderar filen. |
| En fil som du öppnat med **Öppna fil** när ett projekt är öppet | **Spara i projektet…** | Välj filnamn och mapp. Du fortsätter i kopian som sparas i projektet. |
| En separat kopia | **Ladda ned en kopia** | Du hämtar en fil. Länkade bilder och inkluderade filer ligger kvar i projektet. |
| Ett dokument utan skrivbart projekt | **Spara .adoc** | Du hämtar en fil. |

Använd båda projektkommandona om du ändrat både manualen och inkluderade
avsnitt. Spara innan du stänger fönstret.

**Ångra** och **Gör om** följer ordningen på dina ändringar i den sammansatta
manualen. En fil som du öppnat separat har en egen historik. Kommandona
ändrar utkastet. Om någon annan har ändrat filen på disken behåller
programmet ditt utkast och meddelar dig om konflikten. Spara en separat
kopia innan du öppnar den andra versionen.

## Arbeta med block och tabeller

Ett block är en del av sidan, till exempel ett stycke, ett citat eller en
tabell. Välj **Infoga → Infoga block…** för att lägga till ett block.
Använd **Infoga element i löptext…** för en fotnot, en hänvisning eller
ett kortkommando mitt i en mening.

| Uppgift | Verktyg |
| --- | --- |
| Ändra rubrik, ankare, stil, citatkälla eller programmeringsspråk | **Blockegenskaper** |
| Ändra justering, stil eller radbrytningar i ett stycke | **Styckeegenskaper** |
| Välja hur formatering och dokumentattribut ska behandlas | **Textbearbetning** |
| Flytta eller ta bort ett block | **Ordna block** |
| Ändra en grupp av block, till exempel ett längre citat | **Ordna behållare** eller **Behållarstil**. Med **Ta bort omslutande block** behåller du innehållet när det är möjligt. |
| Importera data | **Infoga block… → Tabell → Tabelldata** |
| Ändra tabellens layout eller kolumner | Klicka på pennan vid tabellen. |
| Formatera, flytta, sammanfoga eller dela celler | Klicka i en cell och använd **Egenskaper**. Tryck på **Tabb** för att gå till nästa cell. |

## Infoga ekvationer och diagram

Välj **Infoga ekvation…** för en fristående ekvation eller **Infoga element
i löptext… → Ekvation** för en ekvation i en mening. Välj **Bygg visuellt**
för att kombinera bråk, potenser och rötter. Prova **Bråk**, ange en
täljare och välj **Kvadratrot** under **Typ av nämnare**. Du ser resultatet
medan du skriver.

Öppna ekvationen igen för att ändra en del av den. Om du inte kan redigera
en importerad ekvation i formuläret väljer du **Skapa en ersättning**.
Tryck på **Esc** för att avbryta.

Vissa diagram och den typografiska visningen av ekvationer kräver tillägg
i publiceringsverktyget. Om **Infoga sekvensdiagram…** är tillgängligt kan
du ange deltagare och meddelanden där. Klicka på pennan för att ändra
diagrammet senare.

## Kontrollera sidlayouten i PDF

1. Välj mall och pappersstorlek under **Dokument → Dokumentinställningar**.
   För äldre filer kan **Konvertera titel** eller **Konvertera rubriker**
   visas när programmet har kontrollerat att PDF-filen blir likadan efter
   konverteringen. Du kan ångra ändringen.
2. Välj **Dokument → Sidlayout för PDF…** för att ändra marginaler, omslag,
   titelsida, sidhuvuden, sidfötter, sidnummer och bokmärken. Under
   **Sidgrafik** kan du lägga till en logotyp, en bakgrund eller en
   förgrundsbild. Här finns också inställningar för utskrift, webbadresser,
   radbrytningar i kinesisk och japansk text samt avstavning om det finns
   en ordlista.
3. Klicka i blocket före den önskade sidbrytningen. Välj **Infoga →
   Sidbrytning**. Markera brytningen för att ändra sidorientering, lägga
   in en tom sida eller börja i nästa spalt i en mall med flera spalter.
4. Välj **Spara ändringar i inkluderade filer** om du ändrat avsnitt direkt
   i manualen. Förhandsvisningen använder ditt aktuella utkast och den
   senast sparade versionen av varje inkluderad fil.
5. Välj **Förhandsvisa PDF**. Kontrollera sidbrytningarna och läs
   eventuella **Publiceringsvarningar** om exempelvis saknade bilder.
   Välj **Tillbaka till redigeraren** för att rätta till problem. Med
   **Uppdatera PDF** får du också med ändringar i bilder och mallar.

### Skapa en kopia av en mall

Välj originalmallen under **Nytt dokument** eller **Dokumentinställningar**.
Om **Anpassa mall…** är tillgängligt kan du namnge kopian och välja vad du
vill ändra. Du kan anpassa spalter, avstånd, titelns placering, text i
sidhuvud och sidfot, numrering och stilar för figurer och tabeller. Ge ett
nytt sidhuvud eller en ny sidfot tillräcklig höjd för texten.

Välj **Spara mallkopia**, verkställ inställningarna och välj
**Förhandsvisa PDF**. Behåll originalmallen. Kopian hämtar oförändrade
inställningar därifrån. **Esc** avbryter osparade ändringar. Även om du
ångrar mallvalet finns den sparade kopian kvar för andra dokument.

## Granska en variant för en viss målgrupp

Välj **Innehållsvillkor** för ett block eller **Granska → Villkor för
markerade block…** för flera. Under **Granska → Innehållsvillkor…** ser du
även villkor för dold text. Med **Granska → Förhandsvisa variant…** kan du
prova andra attributvärden i redigeraren och i PDF-filen under arbetspasset.
När du sparar behålls manualens egna värden. Under **Granska** finns även
kommentarer och taggar.

Om du inte kan göra en ändring, beskriv vad du försökte göra och vad du
såg. Använd gärna [checklistan för teknikinformatörer](technical-writer-review.md).
