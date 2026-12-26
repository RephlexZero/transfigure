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
    /// The files in `samples/` to try it with, whose sizes the page tells.
    pub samples: &'static [&'static str],
    pub questions: &'static [(&'static str, &'static str)],
    pub related: &'static [&'static str],
}

impl Page {
    /// What a link to it says.
    pub fn name(&self) -> String {
        match self.slug {
            "merge-pdf" => "Merge PDFs".into(),
            "compress-pdf" => "Compress a PDF".into(),
            _ => format!(".{} to .{}", self.from, self.to),
        }
    }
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
        samples: &["Red boat.heic"],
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
        samples: &["Beach huts.webp"],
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
        samples: &["Beach huts.webp"],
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
        samples: &["Pier.jpg"],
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
        samples: &["Plot plan.png"],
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
        samples: &["Choir rehearsal.m4a"],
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
        samples: &["Plot plan.png"],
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
        samples: &["Choir rehearsal.wav"],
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
        samples: &["Flower.svg"],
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
        samples: &["Harbour.avif"],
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
        samples: &["Choir rehearsal.mp3"],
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
        samples: &["Sea front.mp4"],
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
        samples: &["Garden notes.md"],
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
    Page {
        slug: "merge-pdf",
        from: "pdf",
        to: "pdf",
        title: "Merge PDF files without uploading them: Transfigure",
        description: "Join PDF files into one in your browser, then move, turn or leave out pages. Bookmarks and form answers are kept. No upload, no account, free.",
        heading: "Merge PDFs without an upload",
        facts: "Contracts and statements stay on this device.",
        lede: "Add the files and press the button. If the order is wrong, or a page is upside down, put it right first.",
        about: [
            "Separate files, each with its own pages, bookmarks and form fields.",
            "The same pages in one file, one after the other, in the order you see.",
        ],
        ledger: &[
            (
                "The pages",
                "Copied as they are, at the size they were. Text stays text, and nothing is drawn again.",
            ),
            (
                "The order",
                "The order of the files, until you move something. Press “Show the pages” to see every page and move, turn or leave out any of them.",
            ),
            (
                "Bookmarks and links",
                "They come along and lead to the same pages as before. A bookmark to a page you left out goes with it.",
            ),
            (
                "Forms",
                "Fields keep their answers. If two files use the same field name, one is renamed so that they don’t share an answer.",
            ),
            (
                "Signatures",
                "A digital signature covers one exact file, so it can’t survive a merge. The page says when it has taken one off.",
            ),
        ],
        samples: &["Open day.pdf", "Harbour walk.pdf"],
        questions: &[
            (
                "How do I change the order of the pages?",
                "Show the pages and drag one, or pick it and use Earlier and Later. You can also type the number it should have.",
            ),
            (
                "Can I take pages out or split a file?",
                "Yes. Pick a page and choose “Leave out”. To take a file apart, change “one PDF” in the sentence to “a PDF for every page”.",
            ),
            (
                "One of my files has a password. Will it merge?",
                "Yes, once you type the password. It’s used here for that file only, and the merged copy has none.",
            ),
            (
                "Can I add photos to the same PDF?",
                "Yes. Drop them in with the PDFs and choose .pdf for everything. Each picture gets a page.",
            ),
            (
                "Is there a limit?",
                "There’s none set. PDFs are opened whole, so very large ones need as much memory as they take up.",
            ),
        ],
        related: &["compress-pdf", "pdf-to-jpg", "jpg-to-pdf"],
    },
    Page {
        slug: "compress-pdf",
        from: "pdf",
        to: "pdf",
        title: "Compress a PDF and keep its text sharp: Transfigure",
        description: "Make a PDF smaller in your browser by packing its pictures tighter. The text stays text, and the file never leaves your device. Free, no account.",
        heading: "Compress a PDF, text untouched",
        facts: "The file is made smaller here, on this device.",
        lede: "For a PDF that is too big to send. Photos and scans inside it shrink to what a printed page needs, and the words are left alone.",
        about: [
            "Often holds photos at several times the detail that paper or a screen can show.",
            "The same pages with lighter pictures. It looks the same at normal size, and less sharp if you zoom far into a photo.",
        ],
        ledger: &[
            (
                "Pictures",
                "Reduced to 150 dots an inch and saved as JPEG, but only where that makes them smaller.",
            ),
            (
                "Text and drawings",
                "Not touched. Letters stay sharp at any zoom, and can still be searched and copied.",
            ),
            (
                "What stays as it is",
                "Pictures for four-colour printing, JPEG 2000 pictures, and drawings with few colours.",
            ),
            (
                "Left-overs",
                "Things in the file that no page uses any more are dropped.",
            ),
            (
                "If nothing can be saved",
                "A PDF that is mostly text may hardly shrink. You never get one that is larger.",
            ),
        ],
        samples: &["Harbour walk.pdf"],
        questions: &[
            (
                "How do I get it under a size limit?",
                "Open the formats and type the limit, such as “pdf 2 MB”. The pictures are reduced until it fits, and if it can’t fit, the page says how small it gets.",
            ),
            (
                "Will my scans still be readable?",
                "At 150 dots an inch, ordinary print reads well. Look at the result before you send it, above all if the writing is tiny.",
            ),
            (
                "Why did my file hardly change?",
                "It has few pictures, or they were small already. Text takes little room, and there’s nothing in it to throw away.",
            ),
            (
                "Can I compress several at once?",
                "Yes. Each gets its own smaller copy, and you can save them all as one .zip.",
            ),
            (
                "Does it change the original?",
                "No. You get a new file, and the one you chose stays as it was.",
            ),
        ],
        related: &["merge-pdf", "pdf-to-jpg", "png-to-pdf"],
    },
    Page {
        slug: "pdf-to-jpg",
        from: "pdf",
        to: "jpg",
        title: "Convert PDF to JPG, a picture for each page: Transfigure",
        description: "Turn every page of a PDF into a JPG in your browser, sharp enough to print. Pick the pages you want. Nothing is uploaded. Free, no account.",
        heading: "PDF to JPG, a picture for each page",
        facts: "Pages are drawn on your own device.",
        lede: "For slides, chat or a website that only takes pictures. Every page becomes a .jpg, or only the ones you pick.",
        about: [
            "Pages with text, drawings and photos, which stay sharp at any size. Not everything can show one.",
            "One flat picture. It opens anywhere, but the words in it can’t be selected any more.",
        ],
        ledger: &[
            (
                "Each page",
                "Becomes a .jpg of its own, named after the file and the page number.",
            ),
            (
                "How sharp",
                "Drawn at 200 dots an inch, so an A4 page is 1,654 by 2,339 pixels. Enormous pages are drawn smaller, to fit in memory.",
            ),
            (
                "Fonts",
                "The ones inside the PDF. If it relies on a font it doesn’t hold, one with letters of the same width stands in.",
            ),
            (
                "Notes and forms",
                "Filled-in answers and marks on the page are drawn as they look in a reader.",
            ),
            ("Links", "Gone, because a picture can’t hold any."),
        ],
        samples: &["Harbour walk.pdf"],
        questions: &[
            (
                "Can I convert only some pages?",
                "Yes. All of them are shown when you add the file. Pick one you don’t need and choose “Leave out”.",
            ),
            (
                "Should I use .png instead?",
                "For pages of text or line drawings, yes: the letters have cleaner edges. For photos .jpg is much smaller.",
            ),
            (
                "Can I get the photos out of the PDF as they were?",
                "No. You get pictures of whole pages, not the separate photos on them.",
            ),
            (
                "What if the PDF is locked?",
                "The page asks for the password, uses it for that file and forgets it.",
            ),
            (
                "How do I save them all?",
                "One press. Several pages are saved together as one .zip.",
            ),
        ],
        related: &["merge-pdf", "compress-pdf", "heic-to-jpg"],
    },
    Page {
        slug: "heic-to-pdf",
        from: "heic",
        to: "pdf",
        title: "Convert HEIC to PDF, a page for each photo: Transfigure",
        description: "Put iPhone HEIC photos on A4 or Letter pages as one PDF in your browser, upright and in order. Nothing is uploaded. Free, no account.",
        heading: "HEIC to PDF, a page for each photo",
        facts: "Photos are read here and go nowhere.",
        lede: "For phone photos that have to reach a printer, a form or somebody whose computer can’t open them. Each photo gets a page, upright.",
        about: [
            "Photos from an iPhone, packed small. Plenty of printers, forms and office programs turn them away.",
            "Pages that look the same on every device. Anyone can open one, and every printer knows what to do with it.",
        ],
        ledger: &[
            (
                "The photo",
                "Decoded, turned upright and stored in the .pdf as a JPEG. A .pdf can’t hold a .heic, so the photo is compressed once more.",
            ),
            (
                "The page",
                "A4 with small margins, wide or tall to suit each photo. A photo is never cropped, and a small one isn’t blown up to fill the page.",
            ),
            (
                "Colours",
                "Converted to sRGB, which PDF readers show as it is meant. The page says when it did this.",
            ),
            (
                "Hidden details",
                "Nothing about where, when or with what the photo was taken goes into the .pdf.",
            ),
            (
                "Several photos",
                "They share one .pdf, a page each, in the order of the list.",
            ),
        ],
        samples: &["IMG_2041.heic"],
        questions: &[
            (
                "Do I get one PDF or one for each photo?",
                "Add two or more and the sentence beside them says “Make one PDF”. Change that to “a PDF each” and every photo gets its own file.",
            ),
            (
                "Can I mix HEIC with other pictures?",
                "Yes. A .jpg or a .png can join them, as long as everything you add is a picture.",
            ),
            (
                "Does a sideways photo stay sideways?",
                "No. It’s turned upright, and its page is made wide or tall to match.",
            ),
            (
                "Can the page be as big as the photo?",
                "Yes. Where the sentence names the paper, choose “pages the size of the pictures” in place of A4.",
            ),
            (
                "Is the photo squeezed twice?",
                "Once more, yes. The .heic is decoded and saved inside the .pdf as a JPEG. For a lighter touch, make a .jpg first and put that in a .pdf.",
            ),
        ],
        related: &["jpg-to-pdf", "heic-to-png", "tiff-to-pdf"],
    },
    Page {
        slug: "heic-to-png",
        from: "heic",
        to: "png",
        title: "Convert HEIC to PNG at full size: Transfigure",
        description: "Open iPhone HEIC photos as PNG in your browser, at full size, with transparency and fine shades kept. No upload, no account, free.",
        heading: "HEIC to PNG, at full size",
        facts: "Decoded here, on your own device.",
        lede: "For a photo that has to go into an editor or a design program that wants a .png. It keeps the size it was taken at, and it comes out upright.",
        about: [
            "Photos from an iPhone, packed small by dropping what eyes miss. Editors and websites often turn them away.",
            "Every pixel written down exactly, so saving it again never wears it. The files are big.",
        ],
        ledger: &[
            (
                "The pixels",
                "All that the .heic holds, at the same width and height. Its own packing gave up some detail, and a .png can’t bring that back.",
            ),
            ("Transparency", "Kept, if the photo has any."),
            (
                "Fine shades",
                "A photo with more than 8 bits for each colour keeps its small steps between shades. The page says if a huge one had to be rounded.",
            ),
            (
                "Date, camera and place",
                "The .png carries the date and the camera. Where the photo was taken is left out, which you can change in the sentence beside your files.",
            ),
            (
                "The size",
                "Much bigger than the .heic. You see both sizes before you save.",
            ),
        ],
        samples: &["IMG_2043.heic"],
        questions: &[
            (
                "Why is the .png so much bigger?",
                "A .heic throws detail away to stay small. A .png keeps every pixel it’s given, and a photo has millions that differ.",
            ),
            (
                "Would a .jpg be better?",
                "For sharing or printing, probably: it’s smaller and opens anywhere. Choose .png when the photo will be edited and saved more than once.",
            ),
            (
                "Will the colours match my iPhone?",
                "They’re converted to the standard ones every screen shows, and the page says when that happened. An HDR photo is adapted to an ordinary screen, and you’re told.",
            ),
            (
                "Will the photo be the right way up?",
                "Yes. A turned photo is turned once, before it’s saved, so no program turns it again.",
            ),
            (
                "How many can I convert at once?",
                "As many as your device has room for. They convert several at a time, and you can save the lot as one .zip.",
            ),
        ],
        related: &["heic-to-jpg", "heic-to-pdf", "jpg-to-png"],
    },
    Page {
        slug: "jpg-to-png",
        from: "jpg",
        to: "png",
        title: "Convert JPG to PNG so it stops getting worse: Transfigure",
        description: "Save JPG photos as PNG in your browser, to edit them without losing any more. Nothing is uploaded, and it’s free with no account.",
        heading: "JPG to PNG, so it stops wearing",
        facts: "The pictures never leave the tab.",
        lede: "For a photo you’re about to edit again and again. The .png doesn’t improve it, but saving it once more won’t make it worse.",
        about: [
            "Leaves out what eyes tend to miss, and does so again each time it’s saved. Small, and it opens anywhere.",
            "Keeps every pixel it’s given. Nothing changes when it’s saved again, and a photo makes a big file.",
        ],
        ledger: &[
            (
                "The pixels",
                "The ones you see when the .jpg opens. Blocky marks it already has stay, because a .png can’t take them out.",
            ),
            (
                "The size",
                "Larger, and for a photo usually by a good deal. You see both sizes before you save.",
            ),
            (
                "Turned photos",
                "Upright. A photo taken sideways is turned once and stays that way.",
            ),
            (
                "Colours",
                "A photo in a wide colour profile is converted to the standard colours every screen shows.",
            ),
            (
                "Date and camera",
                "They come along. The place and the owner’s name are left out.",
            ),
        ],
        samples: &["Pier.jpg"],
        questions: &[
            (
                "Will the picture look better?",
                "No. It looks the same, with nothing added and nothing taken away.",
            ),
            (
                "Can I get a see-through background?",
                "Not here. The .png has the same solid background as the .jpg, and removing one is a job for an editor.",
            ),
            (
                "Why not keep the .jpg?",
                "If it won’t be edited again, do. The .png is for a picture that goes through an editor several times.",
            ),
            (
                "Can the .png be made smaller?",
                "Quality has no say, because a .png keeps every pixel. Lower the longest side in the sentence beside your files, or choose .webp.",
            ),
            (
                "Is a .jpeg the same as a .jpg?",
                "Yes. The endings .jpeg, .jpe and .jfif are all treated as .jpg.",
            ),
        ],
        related: &["png-to-jpg", "heic-to-png", "png-to-webp"],
    },
    Page {
        slug: "png-to-webp",
        from: "png",
        to: "webp",
        title: "Convert PNG to WebP, exact or smaller: Transfigure",
        description: "Turn PNG pictures into WebP in your browser. Every pixel and see-through part is kept unless you set a size limit. No upload, free.",
        heading: "PNG to WebP, exact unless you say so",
        facts: "Written on this device and sent nowhere.",
        lede: "For pictures bound for a web page. The .webp is the same picture, and unless you ask for a size limit, the very same pixels.",
        about: [
            "Line by line, with nothing thrown away. Every program opens it, and the files can be large.",
            "Two methods in one format: one keeps every pixel, the other drops detail for size. Every current browser opens it.",
        ],
        ledger: &[
            (
                "The pixels",
                "Written exactly, unless you say otherwise. The .webp holds the same picture the .png did.",
            ),
            ("See-through parts", "Kept, partly see-through pixels too."),
            (
                "A size limit",
                "Type one under the formats, such as “webp 200 KB”. If the exact picture doesn’t fit, it’s saved with less detail, and made smaller still if need be. The page says so.",
            ),
            ("Date and camera", "Come along, if the .png has them."),
            ("The size", "You see both sizes before you save."),
        ],
        samples: &["Plot plan.png"],
        questions: &[
            (
                "Is it really lossless?",
                "By default, yes. For an ordinary 8-bit .png the .webp has the same pixels, so turning it back gives the same picture.",
            ),
            (
                "Why is my .webp bigger than I hoped?",
                "Exact means exact. For a smaller file, type a limit under the formats and let the page trade detail for size.",
            ),
            (
                "Is there a largest picture?",
                "A .webp can be at most 16,383 pixels on a side. Anything larger is refused, with a message that says to choose a smaller size.",
            ),
            (
                "Will every program open a .webp?",
                "Every current browser does. Some older editors don’t, and for those a .png or .jpg is the safer choice.",
            ),
            (
                "What about a photo saved as .png?",
                "The exact method makes a big file from it. Set a limit, and the page gives up detail you’re unlikely to miss.",
            ),
        ],
        related: &["jpg-to-png", "png-to-ico", "webp-to-png"],
    },
    Page {
        slug: "png-to-ico",
        from: "png",
        to: "ico",
        title: "Convert PNG to ICO with several icon sizes: Transfigure",
        description: "Make a Windows or website icon from a PNG in your browser: up to seven sizes from 16 to 256 pixels in one .ico file. No upload, free.",
        heading: "PNG to ICO, several sizes in one file",
        facts: "Your logo stays on this device.",
        lede: "For an icon made from a logo or a drawing you have as a .png. One .ico holds the picture at small, middle and large sizes.",
        about: [
            "One picture at the one size it was made. It’s usually what you start from.",
            "A small file with the same picture at several sizes, so Windows and browsers can take the one that fits.",
        ],
        ledger: &[
            (
                "The sizes",
                "16, 24, 32, 48, 64, 128 and 256 pixels square, as many as your picture has pixels for. One that is 100 pixels wide gives the first five.",
            ),
            (
                "Never enlarged",
                "A size above the picture’s own is left out. One smaller than 16 pixels gives a single icon at its own size.",
            ),
            (
                "A shape that isn’t square",
                "Centred on a transparent square, not stretched and not cropped.",
            ),
            ("See-through parts", "Kept."),
            (
                "A large picture",
                "Reduced first, and the largest icon is 256 pixels.",
            ),
        ],
        samples: &["Flower icon.png"],
        questions: &[
            (
                "Can I choose the sizes?",
                "No. The set is fixed, and a larger picture gives more of it.",
            ),
            (
                "Must the picture be square?",
                "No, but a square one fills the icon. Any other shape is centred on empty space.",
            ),
            (
                "Which pictures work best?",
                "Simple shapes with strong outlines. Fine detail is gone at 16 pixels.",
            ),
            (
                "Can I start from an .svg?",
                "Yes. Choose .ico on the .svg: it’s drawn first, then made into an icon.",
            ),
            (
                "Can I turn an .ico back into a .png?",
                "Yes. Add the .ico and choose .png.",
            ),
        ],
        related: &["png-to-webp", "svg-to-png", "jpg-to-png"],
    },
    Page {
        slug: "flac-to-mp3",
        from: "flac",
        to: "mp3",
        title: "Convert FLAC to MP3, with its tags: Transfigure",
        description: "Turn FLAC tracks into MP3 in your browser, with title, artist and cover picture carried over. Nothing is uploaded. Free, no account.",
        heading: "FLAC to MP3, tags and cover included",
        facts: "Your music is never sent anywhere.",
        lede: "For the copy that goes on a phone, a car stick or an old player. Keep the .flac as it is and make a smaller .mp3 beside it.",
        about: [
            "Lossless: the sound is exactly the original, and so the files are large. Not every player takes it.",
            "Lossy: it keeps what ears pick out and leaves the rest. It plays on practically everything.",
        ],
        ledger: &[
            (
                "Bit rate",
                "Stereo is written at 192 kilobits a second and one channel at 96. The quality control runs from 96 up to 320.",
            ),
            (
                "Tags and cover",
                "Title, artist, album, track, year, genre and the cover picture are written into the .mp3. A cover over 10 MB is left out, and the page says so.",
            ),
            (
                "Studio files",
                "24-bit sound is read in full and rounded once, at the end. Above 48 kHz it comes down to 44.1 or 48, because an .mp3 can’t go higher.",
            ),
            ("Surround", "Mixed down to stereo, and the page says so."),
        ],
        samples: &["Choir rehearsal.flac"],
        questions: &[
            (
                "Will it sound worse than the .flac?",
                "A little, because an .mp3 drops detail that the .flac keeps. How much depends on the quality you pick, and you can play both before you save.",
            ),
            (
                "How much smaller will it be?",
                "It follows the bit rate. A minute of stereo takes about 1.4 MB at 192 kilobits a second and 2.4 MB at 320.",
            ),
            (
                "Can I convert a whole album?",
                "Yes. Drop the folder, or choose every track. Each becomes its own .mp3, and you can save them together as a .zip.",
            ),
            (
                "Does it open a 32-bit .flac?",
                "No. The page refuses it and names the reason, rather than guess.",
            ),
            (
                "Is the end of the track cut off?",
                "No. The .mp3 has the same length as the .flac, last moment included.",
            ),
        ],
        related: &["ogg-to-mp3", "wav-to-mp3", "mp3-to-wav"],
    },
    Page {
        slug: "ogg-to-mp3",
        from: "ogg",
        to: "mp3",
        title: "Convert OGG to MP3 for players that refuse it: Transfigure",
        description: "Turn Ogg Vorbis sound into MP3 in your browser, keeping title, artist and cover. Nothing is uploaded, and it’s free with no account.",
        heading: "OGG to MP3, tags kept",
        facts: "Sound is decoded here, on this device.",
        lede: "For game music, downloads and recordings that a player turns away. The .mp3 plays on almost everything.",
        about: [
            "Vorbis sound in an Ogg wrapper. Free and good, but some phones, cars and older programs don’t know it.",
            "Plays on practically everything, at the price of a second round of lossy packing.",
        ],
        ledger: &[
            (
                "Quality",
                "Both formats drop detail, so a second round loses a little more. Nothing here can bring back what the .ogg left out.",
            ),
            (
                "Bit rate",
                "With no quality chosen, the .mp3 asks for no more than the .ogg had, up to 192 kilobits a second for stereo. A quality you choose is given, up to 320.",
            ),
            (
                "Tags and cover",
                "Title, artist, album and the other comments in the .ogg become .mp3 tags, and the cover picture comes too.",
            ),
            ("Surround", "Mixed down to stereo, and the page says so."),
        ],
        samples: &["Choir rehearsal.ogg"],
        questions: &[
            (
                "Will the .mp3 be bigger than the .ogg?",
                "By default it asks for no more bits than the .ogg had, rounded up to the next usual rate. A higher quality makes it larger without adding any detail.",
            ),
            (
                "What about .opus files?",
                "They’re a different kind of sound in a similar wrapper. Add one and choose .mp3 the same way.",
            ),
            (
                "Does the .ogg change?",
                "No. It’s read and left alone, and the .mp3 is a new file beside it.",
            ),
            (
                "What if the file is damaged?",
                "A damaged moment becomes silence, and a file that ends early is said to be cut short. Either way the page tells you.",
            ),
            (
                "Can I convert a folder of them?",
                "Yes. Drop the folder and each .ogg becomes an .mp3, ready to save as one .zip.",
            ),
        ],
        related: &["flac-to-mp3", "m4a-to-mp3", "wav-to-mp3"],
    },
    Page {
        slug: "tiff-to-pdf",
        from: "tiff",
        to: "pdf",
        title: "Convert TIFF to PDF, every page kept: Transfigure",
        description: "Turn TIFF scans into a PDF in your browser. Each page of a multi-page TIFF becomes a page of the PDF. No upload, no account, free.",
        heading: "TIFF to PDF, every page of the scan",
        facts: "Scans stay on this device.",
        lede: "For a scanner’s .tiff that has to be sent as a PDF. A .tiff of several pages becomes a .pdf with as many.",
        about: [
            "What scanners and print shops use. One file can hold many pages, and nothing is lost, so it’s big.",
            "Pages that open in any reader and print the same everywhere.",
        ],
        ledger: &[
            (
                "Every page",
                "Each page of the .tiff is a page of the .pdf, in the order they were stored.",
            ),
            (
                "The pictures",
                "Every pixel is kept. Nothing becomes a JPEG, so small writing stays sharp.",
            ),
            (
                "The paper",
                "A4 with small margins, wide or tall for each page. A page is never cropped, only shrunk to fit.",
            ),
            (
                "More than one file",
                "Add several .tiff files and all their pages go into one .pdf, following the list.",
            ),
            (
                "The writing",
                "Stays a picture. It can be read, but not searched or selected.",
            ),
        ],
        samples: &["Allotment scan.tiff"],
        questions: &[
            (
                "How many pages will I get?",
                "As many as the .tiff holds. The page reports the count when it has read the file.",
            ),
            (
                "Can I have a .png for each page instead?",
                "Yes. Choose .png and every page becomes a file of its own, named by its page number.",
            ),
            (
                "Will the text be searchable?",
                "No. The pages are pictures of text, and reading the letters isn’t something this site does.",
            ),
            (
                "Which kinds of .tiff open?",
                "The usual ones: colour, grey, black and white, colour-table and CMYK. A kind that can’t be read, such as one packed with ZSTD, is named in the message.",
            ),
            (
                "What if the pages differ in size?",
                "Each page of the .pdf is fitted to its own picture, so mixed sizes are fine.",
            ),
        ],
        related: &["png-to-pdf", "jpg-to-pdf", "heic-to-pdf"],
    },
    Page {
        slug: "json-to-csv",
        from: "json",
        to: "csv",
        title: "Convert JSON to CSV, a row for each record: Transfigure",
        description: "Turn a JSON list of records into CSV in your browser. Nested keys become columns, and nothing is uploaded. Free, no account.",
        heading: "JSON to CSV, a row for each record",
        facts: "Your data stays in this tab.",
        lede: "For an export or an API reply that has to open in a spreadsheet. A list of records becomes a table with a column for each key.",
        about: [
            "Records written as nested text, for programs. Easy for a script, awkward in a spreadsheet.",
            "Plain rows with commas between the values. Every spreadsheet and database reads it.",
        ],
        ledger: &[
            (
                "Rows",
                "A list of objects gives a row each. An object that holds one list of records gives rows from that list, and the page names it. A lone object is one row.",
            ),
            (
                "Columns",
                "The keys, in the order they first appear. A key that only some records have still gets a column, and the others leave its cell empty.",
            ),
            (
                "Nested values",
                "An object inside an object is flattened with a dot, so yield and kg make a column called yield.kg. A list of plain values sits in one cell as a; b; c.",
            ),
            (
                "Numbers",
                "Written with every digit they had, even the twenty-digit ones that a spreadsheet would round.",
            ),
            (
                "Text that starts like a formula",
                "Kept as it is and counted, because a spreadsheet may run text that begins with = or @ when it opens the file.",
            ),
        ],
        samples: &["Plot log.json"],
        questions: &[
            (
                "My JSON isn’t a list of records. What happens?",
                "A list of lists becomes rows with no header. A list of plain values becomes one column called value.",
            ),
            (
                "Can it read JSON Lines?",
                "Yes. A file with one record on each line, such as a .jsonl or .ndjson, is read the same way.",
            ),
            ("What happens to null?", "The cell is left empty."),
            (
                "Will accented letters survive?",
                "Yes. The file is read as UTF-8 or UTF-16 and written as UTF-8. If it says nothing and has to be guessed, the page tells you.",
            ),
            (
                "Can I get a workbook instead?",
                "Yes. Choose .xlsx. A whole number too long for a spreadsheet to hold exactly is saved as text there, and the page says so.",
            ),
        ],
        related: &["csv-to-xlsx", "xlsx-to-csv", "markdown-to-pdf"],
    },
    Page {
        slug: "csv-to-xlsx",
        from: "csv",
        to: "xlsx",
        title: "Convert CSV to XLSX without mangling numbers: Transfigure",
        description: "Make an Excel workbook from a CSV in your browser. Long numbers and leading zeros stay as written, and the delimiter is found for you.",
        heading: "CSV to XLSX, every digit kept",
        facts: "The table never leaves this tab.",
        lede: "For a CSV that a spreadsheet would spoil by opening it. Here it becomes a workbook first, with each value read the careful way.",
        about: [
            "Rows with commas or semicolons between the values. It opens anywhere and says nothing about what a value is.",
            "A workbook with real numbers, a bold first row and columns wide enough to read. Excel, Numbers and Google Sheets open it.",
        ],
        ledger: &[
            (
                "Delimiter and letters",
                "Commas, semicolons, tabs or bars are found from the first rows, and a first line of sep=; is obeyed. A file that doesn’t say how it’s written is read as Windows text, and the page says it guessed.",
            ),
            (
                "Numbers",
                "A column turns into numbers only if every value in it is one. A zero in front, a plus sign, a thousands comma or sixteen digits keeps the whole column as text.",
            ),
            (
                "Decimals",
                "A column of prices written 12.50 becomes numbers that show two decimals.",
            ),
            (
                "Dates",
                "Stay as the text you wrote. They aren’t turned into date cells.",
            ),
            (
                "Text that starts like a formula",
                "Stays text. A cell that begins with = is never run as a formula.",
            ),
        ],
        samples: &["Seed order.csv"],
        questions: &[
            (
                "Why did a whole column stay as text?",
                "One value in it wasn’t a plain number, such as 00420 or n/a. A mixed column would make sums skip the odd ones, so it’s kept as written.",
            ),
            (
                "Is the first row taken as headings?",
                "Yes. It’s set in bold and stays in view as you scroll, and the columns are widened to fit.",
            ),
            (
                "What is the sheet called?",
                "Sheet1. The workbook has that one sheet.",
            ),
            (
                "Can I put several CSV files in one workbook?",
                "No. Every file becomes a workbook of its own.",
            ),
            (
                "A quotation mark was never closed. Now what?",
                "It’s read as an ordinary character, so it can’t swallow the rest of the file, and the page says so.",
            ),
        ],
        related: &["xlsx-to-csv", "json-to-csv", "markdown-to-pdf"],
    },
    Page {
        slug: "xlsx-to-csv",
        from: "xlsx",
        to: "csv",
        title: "Convert XLSX to CSV, a file for each sheet: Transfigure",
        description: "Save Excel sheets as CSV in your browser. Hidden sheets are left out, dates come out as dates, and nothing is uploaded. Free.",
        heading: "XLSX to CSV, a file for each sheet",
        facts: "The workbook stays on this device.",
        lede: "For a workbook that has to go into a database, a script or a form that wants plain text. Each visible sheet becomes a .csv of its own.",
        about: [
            "Sheets, formulas, formats and fonts in one file, which only spreadsheet programs open.",
            "One table of plain text, without sheets, formulas or fonts. It’s what databases and scripts want.",
        ],
        ledger: &[
            (
                "Sheets",
                "One .csv for each sheet, named after the workbook and the sheet. A workbook with a single sheet gives a single .csv.",
            ),
            (
                "Hidden sheets",
                "Left out, and the page names them. If every sheet is hidden, all of them are converted and the page says that.",
            ),
            (
                "Dates and times",
                "Written as 2026-03-14 and 08:15:30, or 2024-03-01T12:30:00 when there’s a time of day. Durations count hours past 24, as in 36:05:07.",
            ),
            (
                "Formulas",
                "A formula gives the result that was saved with it. A file made by a program that never calculated it has none, so the formula itself is written, and the page says so.",
            ),
            (
                "Numbers",
                "Written plainly, so £3.20 becomes 3.2. A format that only pads with zeros, such as 00042, keeps its zeros.",
            ),
        ],
        samples: &["Plot sheets.xlsx"],
        questions: &[
            (
                "Can I get just one sheet?",
                "Not from this page yet. Every visible sheet is converted, and you keep the ones you want from the .zip.",
            ),
            (
                "Can I have every sheet in one file?",
                "Choose .json instead. Several sheets make one object, with each sheet’s records under its name.",
            ),
            (
                "Does it open an .xls or an .ods?",
                "Yes. Add one and choose .csv, and it’s handled the same way.",
            ),
            (
                "What is written for a cell with an error?",
                "The error as the spreadsheet showed it, such as #DIV/0! or #N/A.",
            ),
            (
                "Is text that starts with = safe?",
                "It’s kept as written, and the page counts such cells, because a spreadsheet may run them when the .csv is opened.",
            ),
        ],
        related: &["csv-to-xlsx", "json-to-csv", "markdown-to-pdf"],
    },
];
