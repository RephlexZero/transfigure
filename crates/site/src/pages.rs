//! The words of each conversion's own page. They say only what the converter
//! does today; `tests/pages.rs` and `e2e/site.mjs` hold them to it.

use formats::Id;

pub struct Page {
    pub slug: &'static str,
    pub from: Id,
    pub to: Id,
    pub title: &'static str,
    pub description: &'static str,
    pub heading: &'static str,
    pub facts: &'static str,
    pub lede: &'static str,
    /// What the two formats are like.
    pub about: [&'static str; 2],
    /// What happens to each part of the file.
    pub ledger: &'static [(&'static str, &'static str)],
    /// The file in `samples/` to try it with, whose sizes the page tells.
    pub sample: &'static str,
    pub questions: &'static [(&'static str, &'static str)],
    pub related: &'static [&'static str],
}

pub static PAGES: &[Page] = &[
    Page {
        slug: "heic-to-jpg",
        from: "heic",
        to: "jpg",
        title: "Convert HEIC to JPG without an upload: Transfigure",
        description: "Turn iPhone HEIC photos into JPG in your browser. Whole folders at once, the right way up, and nothing is uploaded. Free, with no account.",
        heading: "HEIC to JPG without an upload",
        facts: "Your photos stay on this device.",
        lede: "One photo or a whole folder. They come out the right way up, and as one .zip if there are several.",
        about: [
            "Blocks from 64 pixels down to 8, fitted to the picture. Small files, but many programs and websites can’t open them.",
            "The same 8-pixel block everywhere. Bigger files, and practically everything opens them.",
        ],
        ledger: &[
            (
                "The picture",
                "Kept at full size and turned the right way up. At high quality you’re unlikely to see a difference.",
            ),
            (
                "The size",
                "Usually larger. You see both sizes, and can trade quality for size while you watch.",
            ),
            (
                "Date, camera and place",
                "The date and camera come along. The place stays behind, unless you choose “with everything about it”.",
            ),
            (
                "Colours",
                "Wide iPhone colours are converted to the ones every screen shows, so the photo doesn’t look washed out elsewhere.",
            ),
            (
                "Your .heic",
                "Untouched. Transfigure reads it and writes a new file.",
            ),
        ],
        sample: "Red boat.heic",
        questions: &[
            (
                "Will the photos be the right way up?",
                "Yes. Turned photos are turned back before they’re saved, so they open upright everywhere.",
            ),
            (
                "Does the .jpg keep the date and place?",
                "It keeps the date and camera, and leaves out the place. You can keep everything, or nothing, in the sentence beside your files.",
            ),
            (
                "Will the .jpg be bigger?",
                "Usually, yes. HEIC packs a photo tighter. If size matters, choose “Adjust the size” afterwards and pull the red bar in, or pick .webp or .avif.",
            ),
            (
                "Can I convert a whole folder?",
                "Yes. Drop the folder on the page, or choose as many photos as you like. They convert several at a time and save as one .zip.",
            ),
            (
                "What about Live Photos?",
                "The still picture converts. The few seconds of movement are a separate video that an iPhone keeps next to the .heic.",
            ),
            (
                "Are my photos uploaded?",
                "No. The converter is part of this page and runs on your device. Once it is saved there, it carries on without a connection.",
            ),
        ],
        related: &["avif-to-jpg", "jpg-to-pdf", "png-to-jpg"],
    },
    Page {
        slug: "webp-to-png",
        from: "webp",
        to: "png",
        title: "Convert WebP to PNG, pixel for pixel: Transfigure",
        description: "Save WebP pictures as PNG in your browser, with every pixel and see-through part as it was. No upload, no account, and free.",
        heading: "WebP to PNG, pixel for pixel",
        facts: "Opened and saved on this device.",
        lede: "For a picture saved from a website that your editor won’t open. What you see in the .webp is exactly what lands in the .png.",
        about: [
            "Made for web pages: 16-pixel squares that split where there is detail. Some editors and older programs refuse it.",
            "Line by line, with nothing thrown away. Every editor opens it, and saving it again never wears it down.",
        ],
        ledger: &[
            (
                "The pixels",
                "Exactly the ones in the .webp. Marks that its compression left behind stay too: a .png can’t put back what is gone.",
            ),
            (
                "See-through parts",
                "Stay see-through, soft edges included.",
            ),
            (
                "The size",
                "Often several times larger, because a photo stored exactly takes room.",
            ),
            (
                "Movement",
                "A moving .webp gives its first frame, and the page tells you so.",
            ),
        ],
        sample: "Beach huts.webp",
        questions: &[
            (
                "Why did the website give me a .webp?",
                "Because it loads faster. Many sites send .webp to any browser that takes it, whatever the picture was called.",
            ),
            (
                "Does the picture get sharper as a .png?",
                "No. It stops getting worse, which matters if you mean to edit it and save it more than once.",
            ),
            (
                "My .png is huge. What can I do?",
                "If it’s a photo, choose .jpg here instead. If it has few colours, such as a logo, .png is usually the small one already.",
            ),
            (
                "Can I do a hundred at once?",
                "Yes. Drop them together. Several convert side by side, and you save the lot as one .zip.",
            ),
        ],
        related: &["webp-to-jpg", "svg-to-png", "png-to-pdf"],
    },
    Page {
        slug: "webp-to-jpg",
        from: "webp",
        to: "jpg",
        title: "Convert WebP to JPG on your own device: Transfigure",
        description: "Change WebP images to JPG that opens in any program, in your browser. Choose the quality or a size limit. Nothing is uploaded.",
        heading: "WebP to JPG that opens anywhere",
        facts: "Nothing leaves this tab.",
        lede: "For attachments, forms and old programs that have never heard of .webp. You can also type a limit, such as jpg 200 KB.",
        about: [
            "Newer than the programs that reject it. It keeps photos small by guessing each square from its neighbours.",
            "From 1992, and still the one picture format that nothing refuses.",
        ],
        ledger: &[
            (
                "Detail",
                "Both formats drop a little. At high quality the second loss is hard to find even side by side.",
            ),
            (
                "Clear backgrounds",
                "Turn white, since a .jpg has no see-through. If you need them clear, take .png.",
            ),
            (
                "The size",
                "Expect a somewhat larger file for the same look. The quality is yours to set.",
            ),
            (
                "Hidden details",
                "The date and camera come along if the .webp has them. The place does not.",
            ),
        ],
        sample: "Beach huts.webp",
        questions: &[
            (
                "A form wants a .jpg under 200 KB. Can I set that?",
                "Yes. Open the formats on the red plate and type “jpg 200 KB”. The quality is lowered just far enough, and the size only if it has to be.",
            ),
            (
                "Can’t I just rename the file?",
                "The name would change and the contents wouldn’t. Some programs look inside and still refuse it.",
            ),
            (
                "What becomes of a moving .webp?",
                "You get the first frame as a still. A .jpg can’t move.",
            ),
            (
                "Which quality should I pick?",
                "High suits nearly everything. Take the best for prints, and medium when the file only has to be looked at on a phone.",
            ),
        ],
        related: &["webp-to-png", "png-to-jpg", "jpg-to-pdf"],
    },
    Page {
        slug: "jpg-to-pdf",
        from: "jpg",
        to: "pdf",
        title: "Put JPG photos into one PDF, privately: Transfigure",
        description: "Make one PDF from JPG photos or scans in your browser, on A4 or Letter pages. Your pictures aren’t squeezed again or uploaded.",
        heading: "JPG to PDF, one file for all of them",
        facts: "Receipts and letters stay with you.",
        lede: "Photos of receipts, forms or homework, in one file that prints. Each picture gets a page, in the order they’re listed.",
        about: [
            "One picture, one file. Sending twelve pages this way means twelve attachments.",
            "Pages in a fixed order that print the same everywhere. It’s what offices and schools ask for.",
        ],
        ledger: &[
            (
                "The picture",
                "Goes in untouched. It isn’t compressed a second time, so the .pdf shows exactly what the .jpg did.",
            ),
            (
                "Its hidden details",
                "Don’t go in: not the place, the owner’s name or the camera’s serial number.",
            ),
            (
                "The paper",
                "A4 with small margins, each page turned to suit its picture. Letter, wide margins, or a page the size of the picture are a choice away.",
            ),
            ("The size", "About that of the pictures added together."),
            (
                "Writing in the picture",
                "Stays a picture. You can read it, but not search or copy it.",
            ),
        ],
        sample: "Pier.jpg",
        questions: &[
            (
                "How do I get one PDF and not five?",
                "Add all the pictures together. The sentence beside them says “Make one PDF”. Change it to “a PDF each” for the other way.",
            ),
            (
                "In what order do the pages come?",
                "As the files are listed, which is the order your device hands them over, usually by name. Moving pages around isn’t possible here yet.",
            ),
            (
                "Can the PDF be kept under a limit?",
                "Yes. Type “pdf 2 MB” under the formats and the pictures are compressed until they fit. Without a limit they’re left alone.",
            ),
            (
                "Can I mix in a .png or a photo from an iPhone?",
                "Yes. Any picture can join, as long as everything in the batch is a picture.",
            ),
        ],
        related: &["png-to-pdf", "heic-to-jpg", "markdown-to-pdf"],
    },
    Page {
        slug: "png-to-jpg",
        from: "png",
        to: "jpg",
        title: "Convert PNG to JPG and see what it costs: Transfigure",
        description: "Make PNG images smaller as JPG in your browser and compare the two before you save. Set a quality or a size limit. No upload.",
        heading: "PNG to JPG, much smaller for photos",
        facts: "Compared side by side, on this device.",
        lede: "Best for photos that were saved as .png. For screenshots and drawings, look closely at the letters before you throw the original away.",
        about: [
            "Holds every pixel exactly. Lovely for a logo, wasteful for a holiday photo.",
            "Leaves out what eyes tend to miss. Photos shrink a great deal, and crisp letters can gain a faint haze.",
        ],
        ledger: &[
            (
                "Photos",
                "Come out far smaller and look the same at a normal distance.",
            ),
            (
                "Text and thin lines",
                "May show faint smudges at their edges. The slider on the poster lets you check.",
            ),
            (
                "See-through areas",
                "Become white, because the format has nowhere to keep them.",
            ),
            (
                "Deep colour",
                "A 16-bit .png is brought down to the 8 bits a .jpg can hold.",
            ),
        ],
        sample: "Plot plan.png",
        questions: &[
            (
                "My .jpg came out bigger. How?",
                "Flat drawings with few colours suit .png so well that .jpg can’t beat it. Keep the .png, or try .webp.",
            ),
            (
                "Can I choose the background colour?",
                "Not here: it’s white. If you need another one, fill it in an editor first.",
            ),
            (
                "Will it look worse every time I convert?",
                "Each new .jpg made from a .jpg loses a little. Keep the .png as the master and always start from it.",
            ),
            (
                "Is there a way to see the difference?",
                "Yes. When it’s done, drag the line across the picture: the original is on one side and the new file on the other.",
            ),
        ],
        related: &["heic-to-jpg", "webp-to-jpg", "png-to-pdf"],
    },
    Page {
        slug: "m4a-to-mp3",
        from: "m4a",
        to: "mp3",
        title: "Convert M4A to MP3 in your browser: Transfigure",
        description: "Turn iPhone voice memos and iTunes M4A files into MP3 without uploading them. Titles, artists and covers come along. Free.",
        heading: "M4A to MP3, titles and all",
        facts: "Your recordings are heard by nobody else.",
        lede: "Voice memos, lectures and old iTunes songs, both the ordinary kind and Apple Lossless.",
        about: [
            "What iPhones record and Apple’s shops used to sell. Car stereos and older players often skip it.",
            "Plays on anything with a speaker, from a 1999 pocket player to a hotel alarm clock.",
        ],
        ledger: &[
            (
                "The sound",
                "192 kilobits a second for stereo at high quality. Both formats drop sounds you’d hardly notice, so a second loss is there but small.",
            ),
            (
                "Title, artist and cover",
                "Copied across, so the song keeps its name in your player.",
            ),
            ("Surround sound", "Mixed down to stereo."),
            (
                "Length",
                "The same to within a moment. The short silence that encoders add at the start is taken off.",
            ),
        ],
        sample: "Choir rehearsal.m4a",
        questions: &[
            (
                "Do voice memos work?",
                "Yes. Share the memo to Files, or send it to your computer, and add it here.",
            ),
            (
                "What about songs bought long ago?",
                "Those with copy protection, which end in .m4p, can’t be opened. The ones ending in .m4a can.",
            ),
            (
                "Is Apple Lossless supported?",
                "Yes. If you’d rather lose nothing at all, choose .flac instead of .mp3.",
            ),
            (
                "Can I hear it before I save it?",
                "Yes. Two buttons on the poster play the original and the result.",
            ),
            (
                "How long can a recording be?",
                "Hours are fine. Sound is read a piece at a time and doesn’t have to fit in memory all at once.",
            ),
        ],
        related: &["wav-to-mp3", "mp4-to-mp3", "mp3-to-wav"],
    },
    Page {
        slug: "png-to-pdf",
        from: "png",
        to: "pdf",
        title: "PNG to PDF for printing screenshots: Transfigure",
        description: "Put PNG screenshots, diagrams or scans on A4 or Letter pages as one PDF, without blurring a letter. Made in your browser.",
        heading: "PNG to PDF, sharp to the last letter",
        facts: "Made in this tab, not on a server.",
        lede: "Screenshots, diagrams and signed forms, on pages you can print or attach. Add several and they share one file.",
        about: [
            "Right for screens: every dot kept. Awkward to print, because each program picks its own scale.",
            "A sheet with edges and margins, so what you see is what the printer does.",
        ],
        ledger: &[
            (
                "Every dot",
                "Kept. Small writing in a screenshot stays as crisp as it was.",
            ),
            (
                "The scale",
                "The picture is fitted inside the margins and never cropped.",
            ),
            (
                "Tall or wide",
                "Each page turns to match, or you can hold all of them upright.",
            ),
            (
                "Glassy backgrounds",
                "Show the white of the page behind them.",
            ),
        ],
        sample: "Plot plan.png",
        questions: &[
            (
                "Can I get a page exactly as big as the picture?",
                "Yes. In the sentence beside your files, change “A4 pages” to “pages the size of the pictures”.",
            ),
            (
                "Will the text in my screenshot be searchable?",
                "No. It’s still a picture of text. Recognising letters isn’t something this site does.",
            ),
            (
                "The .pdf is too big to email. What now?",
                "Type a limit under the formats, for example “pdf 5 MB”. The pictures are then compressed to fit.",
            ),
            (
                "Can I put screenshots and photos in the same file?",
                "Yes, whatever kind of picture they are. Add them together.",
            ),
        ],
        related: &["jpg-to-pdf", "png-to-jpg", "markdown-to-pdf"],
    },
    Page {
        slug: "wav-to-mp3",
        from: "wav",
        to: "mp3",
        title: "Convert WAV to MP3 without sending it anywhere: Transfigure",
        description: "Shrink WAV recordings to MP3 in your browser, about seven times smaller for CD sound. Play both before you save. No upload.",
        heading: "WAV to MP3, a fraction of the size",
        facts: "Unreleased songs stay unreleased.",
        lede: "Mixes, interviews and field recordings, small enough to send. There’s no upload to wait for, however long they are.",
        about: [
            "Every moment of sound written out in full: about 10 MB for a minute of CD quality.",
            "Keeps what ears pick out and drops the rest: about 1.4 MB for that same minute at high quality.",
        ],
        ledger: &[
            (
                "Bitrate",
                "192 kilobits a second for stereo and 96 for one channel. “The best” gives 320.",
            ),
            (
                "Studio files",
                "24-bit and floating-point .wav files are read in full. The rounding happens once, at the end.",
            ),
            (
                "Loud peaks",
                "If a file goes louder than an .mp3 can hold, the peaks are cut to fit and the page says so.",
            ),
            (
                "Tags",
                "The title and artist in the .wav are carried over where there are any.",
            ),
        ],
        sample: "Choir rehearsal.wav",
        questions: &[
            (
                "Will I hear the difference?",
                "On most music and speech at high quality, very few people can. Listen to both on the poster and decide.",
            ),
            (
                "Should I keep the .wav?",
                "If you may edit it again, yes. An .mp3 is for listening and sending.",
            ),
            (
                "What if I want it smaller without losing anything?",
                "Choose .flac. It’s about half the size of the .wav and gives back the very same samples.",
            ),
            (
                "How long does an hour take?",
                "It depends on your device, and the button shows how far it has got. You can carry on in another tab.",
            ),
        ],
        related: &["m4a-to-mp3", "mp3-to-wav", "mp4-to-mp3"],
    },
    Page {
        slug: "svg-to-png",
        from: "svg",
        to: "png",
        title: "Convert SVG to PNG as your browser draws it: Transfigure",
        description: "Turn SVG logos and icons into PNG pictures, drawn by your own browser with see-through backgrounds kept. Nothing is uploaded.",
        heading: "SVG to PNG, drawn by your browser",
        facts: "Drawn here, with your own fonts.",
        lede: "For a logo or an icon that has to go where drawings aren’t accepted. The page draws it just as a web page would.",
        about: [
            "Instructions for drawing, not dots. It’s sharp at any size, but slides, forms and chat programs often turn it away.",
            "A fixed grid of dots. It goes anywhere, at the one size it was made.",
        ],
        ledger: &[
            (
                "Shapes and gradients",
                "Drawn by the browser you’re using, so they look as they do on a web page.",
            ),
            ("The background", "Stays clear if the drawing has none."),
            (
                "How many dots",
                "The width and height that the drawing itself gives.",
            ),
            (
                "Lettering",
                "Uses the fonts on this device. If one is missing, another stands in, as on any page.",
            ),
            (
                "Scripts and outside pictures",
                "Never run and never fetched. A drawing can’t phone home from here.",
            ),
        ],
        sample: "Flower.svg",
        questions: &[
            (
                "Can I make a bigger .png than the drawing says?",
                "Not yet. Change the width and height at the top of the .svg in a text editor, then add it again.",
            ),
            (
                "Why is part of my drawing missing?",
                "It may point to a picture on another website. Those aren’t fetched, so nobody learns that you opened the file.",
            ),
            (
                "Is an .svg from a stranger safe to open here?",
                "It’s turned into a flat picture first. Code inside it has nothing to run in.",
            ),
            (
                "Can I get an icon for Windows?",
                "Yes. Choose .ico, which holds several sizes in one file.",
            ),
        ],
        related: &["webp-to-png", "png-to-jpg", "png-to-pdf"],
    },
    Page {
        slug: "avif-to-jpg",
        from: "avif",
        to: "jpg",
        title: "Convert AVIF to JPG when nothing opens it: Transfigure",
        description: "Open AVIF pictures and save them as JPG that any program takes. It happens in your browser, with no upload and no account.",
        heading: "AVIF to JPG, when nothing opens it",
        facts: "Read by the page, kept by you.",
        lede: "You saved a picture and got an .avif. Here it becomes something your photo program, your printer and your aunt can open.",
        about: [
            "Blocks up to 128 pixels wide, divided over and over. Tiny files, but plenty of software hasn’t caught up.",
            "Needs more room for the same photo and asks nothing of the program that opens it.",
        ],
        ledger: &[
            (
                "How it looks",
                "Very close to the .avif. Skies and other smooth areas are the place to check.",
            ),
            (
                "How big it gets",
                "Often twice the size or more, because .avif is so good at packing.",
            ),
            ("Clear parts", "Are filled with white."),
            (
                "Which way is up",
                "Settled before saving, so it doesn’t depend on the program that opens it.",
            ),
        ],
        sample: "Harbour.avif",
        questions: &[
            (
                "Where do .avif files come from?",
                "Mostly from websites that want to load quickly, and from some newer Android phones.",
            ),
            (
                "Would .png be better?",
                "If you plan to edit the picture, perhaps: it loses nothing further. The file will be a good deal larger.",
            ),
            (
                "Can I go the other way?",
                "Yes. Add a .jpg and choose .avif. Packing it takes a while on a big photo.",
            ),
        ],
        related: &["heic-to-jpg", "webp-to-jpg", "png-to-jpg"],
    },
    Page {
        slug: "mp3-to-wav",
        from: "mp3",
        to: "wav",
        title: "Convert MP3 to WAV for editing: Transfigure",
        description: "Unpack MP3 files to WAV in your browser for an editor, sampler or CD. The right length, without the gap MP3 adds. No upload.",
        heading: "MP3 to WAV, ready for editing",
        facts: "Unpacked in this tab.",
        lede: "Some editors, samplers and phone systems only take .wav. This unpacks an .mp3 into one, trimmed to its true length.",
        about: [
            "Packed for listening. An editor has to unpack it before it can cut it.",
            "Plain samples, one after another. Every editor works on it directly.",
        ],
        ledger: &[
            (
                "How it sounds",
                "Just like the .mp3. What was dropped when that was made doesn’t come back.",
            ),
            ("The size", "Seven to ten times larger is normal."),
            (
                "Start and end",
                "The sliver of silence that .mp3 files carry at both ends is removed when the file says how long it is.",
            ),
            ("Rate and channels", "Stay as they were."),
        ],
        sample: "Choir rehearsal.mp3",
        questions: &[
            (
                "Does this improve the quality?",
                "No, and nothing can. It only means that further edits won’t cost you any more.",
            ),
            (
                "I want to burn a CD. Is this right?",
                "Yes, if the .mp3 is 44.1 kHz stereo, as most music is. Burning programs take care of the rest.",
            ),
            (
                "Is there something smaller that editors like?",
                "Try .flac. Many editors open it, and it’s roughly half the size with the same samples inside.",
            ),
            (
                "Do the loops line up?",
                "They should. Loops made with a modern encoder say where they begin and end, and that is respected.",
            ),
        ],
        related: &["wav-to-mp3", "m4a-to-mp3", "mp4-to-mp3"],
    },
    Page {
        slug: "mp4-to-mp3",
        from: "mp4",
        to: "mp3",
        title: "Take the sound out of an MP4 as MP3: Transfigure",
        description: "Get the soundtrack of an MP4 video as an MP3, in your browser. Big videos needn’t be uploaded, and nothing is stored.",
        heading: "MP4 to MP3, just the sound",
        facts: "The video never leaves your device.",
        lede: "A talk, a lesson or a concert you filmed, to listen to on the way home. The picture is left behind.",
        about: [
            "Picture and sound together. Nearly all of its weight is picture.",
            "Only the sound, small enough for a phone or a podcast app.",
        ],
        ledger: &[
            ("The picture", "Left out. You get sound alone."),
            (
                "Several languages",
                "Only the first soundtrack is used, and you’re told if there were more.",
            ),
            (
                "Time",
                "Nothing is sent anywhere, so a video of a gigabyte starts at once.",
            ),
            (
                "Quality",
                "High unless you change it. It can’t be better than the sound the camera recorded.",
            ),
        ],
        sample: "Sea front.mp4",
        questions: &[
            (
                "Do videos from an iPhone work?",
                "Yes, .mov files as well as .mp4.",
            ),
            (
                "Can I convert a video from a streaming site?",
                "Only a file you have. This page can’t fetch anything from an address, and protected videos can’t be opened.",
            ),
            (
                "Can I take only one part of it?",
                "Not yet. Convert it whole and trim the .mp3 in an editor.",
            ),
            (
                "My video has no sound, and I got an error. Why?",
                "There was nothing to take out. The page says when a video has no soundtrack it can read.",
            ),
        ],
        related: &["m4a-to-mp3", "mp3-to-wav", "wav-to-mp3"],
    },
    Page {
        slug: "markdown-to-pdf",
        from: "md",
        to: "pdf",
        title: "Markdown to PDF with real headings and links: Transfigure",
        description: "Turn Markdown notes into a tidy PDF in your browser: headings, tables, code and links in place, in any alphabet. No upload.",
        heading: "Markdown to PDF that reads well",
        facts: "Your notes stay yours.",
        lede: "Write in plain text, hand over something that looks finished. There’s nothing to install and no template to fight.",
        about: [
            "Plain text with a few marks: # for a heading, stars for emphasis. Fine to write, odd to hand to anyone else.",
            "Laid out on A4 pages with proper headings, ready to send or print.",
        ],
        ledger: &[
            (
                "Headings",
                "Set in larger type, and listed as bookmarks so a reader can jump between them.",
            ),
            (
                "Tables, lists and code",
                "All drawn as such. Code keeps its spacing.",
            ),
            ("Links", "Still work when clicked."),
            (
                "Pictures from the web",
                "Not fetched, so they’re missing, and the page tells you which.",
            ),
            (
                "Other alphabets",
                "Greek, Cyrillic, Arabic, Hebrew, Chinese, Japanese and more are drawn with fonts that travel inside the file.",
            ),
        ],
        sample: "Garden notes.md",
        questions: &[
            (
                "Which kind of Markdown is it?",
                "The common kind, with the additions GitHub made popular: tables, task lists, footnotes and struck-out words.",
            ),
            (
                "Can I change the fonts or colours?",
                "No. There’s one plain look. For your own, convert to .docx and style it in a word processor.",
            ),
            (
                "Can screen readers follow the result?",
                "Yes. The file says what is a heading, a list or a table, not only how it looks.",
            ),
            (
                "What else can my notes become?",
                "A Word document, a web page or bare text. Choose one on the red plate.",
            ),
        ],
        related: &["jpg-to-pdf", "png-to-pdf"],
    },
];
