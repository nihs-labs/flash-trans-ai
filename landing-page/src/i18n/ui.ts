// UI strings of the landing page in vi / en / ja (SPEC-016). Vietnamese copy follows the
// approved mockup (docs/design/landing-mockup.html); en / ja are equivalent rewrites.
// Product numbers (RAM, versions, models) are NOT written here: they come from data/product.ts.

import type { Lang } from "./langs";

export type PageKey =
  | "home"
  | "download"
  | "whatsNew"
  | "guides"
  | "help"
  | "faq"
  | "facts"
  | "about"
  | "privacy"
  | "terms"
  | "licenses";

/** Page path without language prefix. */
export const PAGE_PATHS: Record<PageKey, string> = {
  home: "/",
  download: "/download/",
  whatsNew: "/whats-new/",
  guides: "/guides/",
  help: "/help/",
  faq: "/faq/",
  facts: "/facts/",
  about: "/about/",
  privacy: "/privacy/",
  terms: "/terms/",
  licenses: "/licenses/",
};

interface PageMeta {
  /** `<title>`, ≤ 60 characters (AC-016-02). */
  title: string;
  /** meta description, 70–160 characters (AC-016-02). */
  description: string;
  /** Visible `<h1>` and breadcrumb label. */
  h1: string;
}

const vi = {
  meta: {
    home: {
      title: "FlashTransAI — Dịch màn hình Việt, Anh, Nhật offline",
      description:
        "Dịch tài liệu kỹ thuật tiếng Nhật, tiếng Anh cho dân IT: đặc tả, file thiết kế, màn hình hệ thống. AI chạy offline, miễn phí, máy yếu vẫn dùng được.",
      h1: "Dịch mọi vùng trên màn hình, ngay trên máy bạn",
    },
    download: {
      title: "Tải FlashTransAI cho macOS, Windows, Linux",
      description:
        "Tải FlashTransAI miễn phí cho macOS (Apple Silicon), Windows và Linux. Kèm kích thước, mã SHA-256 để kiểm tra tệp và cấu hình máy cần có.",
      h1: "Tải FlashTransAI",
    },
    whatsNew: {
      title: "Có gì mới trong FlashTransAI — ghi chú phát hành",
      description:
        "Ghi chú phát hành của FlashTransAI: tính năng mới, cải thiện và lỗi đã sửa trong từng phiên bản, mới nhất ở trên cùng.",
      h1: "Có gì mới",
    },
    guides: {
      title: "Hướng dẫn dùng FlashTransAI — tài liệu IT, chọn model",
      description:
        "Các bài hướng dẫn dịch tài liệu kỹ thuật, đặc tả tiếng Nhật cho dân IT, chọn model AI offline cho máy yếu, và dùng FlashTransAI với game, phụ đề phim.",
      h1: "Hướng dẫn",
    },
    faq: {
      title: "Câu hỏi thường gặp về FlashTransAI",
      description:
        "Giải đáp nhanh về FlashTransAI: có miễn phí không, máy không có GPU có chạy được không, có cần mạng không, dịch được ngôn ngữ nào.",
      h1: "Câu hỏi thường gặp",
    },
    facts: {
      title: "FlashTransAI là gì — dữ kiện sản phẩm",
      description:
        "Dữ kiện ngắn gọn về FlashTransAI: là gì, hệ điều hành, ngôn ngữ, giá, chạy offline, cấu hình tối thiểu, model AI và nhà phát triển.",
      h1: "FlashTransAI là gì — dữ kiện",
    },
    about: {
      title: "Giới thiệu FlashTransAI — vì sao và nguyên tắc",
      description:
        "FlashTransAI là dự án mã nguồn mở của một nhà phát triển độc lập, giúp dân IT đọc và dịch tài liệu tiếng Nhật, tiếng Anh ngay trên máy, chạy offline.",
      h1: "Giới thiệu",
    },
    privacy: {
      title: "Chính sách quyền riêng tư — FlashTransAI",
      description:
        "FlashTransAI đọc chữ và dịch hoàn toàn trên máy bạn. Ảnh chụp, chữ trên màn hình và bản dịch không bao giờ được gửi lên mạng.",
      h1: "Chính sách quyền riêng tư",
    },
    terms: {
      title: "Điều khoản sử dụng — FlashTransAI",
      description:
        "Điều khoản sử dụng ứng dụng và website FlashTransAI: quyền dùng miễn phí, bản dịch do AI tạo chỉ để tham khảo, giới hạn trách nhiệm.",
      h1: "Điều khoản sử dụng",
    },
    help: {
      title: "Trợ giúp FlashTransAI — cài đặt, quyền, sự cố",
      description:
        "Tài liệu tra cứu FlashTransAI: cài đặt theo hệ điều hành, cấp quyền, chọn model, bảng phím tắt, xử lý sự cố và việc app dùng mạng.",
      h1: "Trợ giúp",
    },
    licenses: {
      title: "Nguồn dữ liệu & giấy phép — FlashTransAI",
      description:
        "Danh sách dữ liệu từ điển, thư viện và model AI bên thứ ba mà FlashTransAI dùng, cùng giấy phép, tác giả và đường dẫn tới nguồn gốc.",
      h1: "Nguồn dữ liệu & giấy phép",
    },
  } satisfies Record<PageKey, PageMeta>,

  nav: {
    main: "Chính",
    features: "Tính năng",
    guides: "Hướng dẫn",
    whatsNew: "Có gì mới",
    faq: "Câu hỏi",
    help: "Trợ giúp",
    language: "Ngôn ngữ",
    download: "Tải miễn phí",
    home: "Trang chủ",
    skip: "Bỏ qua tới nội dung",
    toDark: "Chuyển sang giao diện tối",
    toLight: "Chuyển sang giao diện sáng",
    source: "Mã nguồn trên GitHub",
  },

  dl: {
    for: "Tải cho",
    alsoFor: "Cũng có cho",
    seeAll: "Tất cả bản tải",
    perks: ["Miễn phí", "Không cần GPU", "Từ {ram} GB RAM"],
    comingSoon: "Sắp phát hành",
    soonFor: "{os} · Sắp phát hành",
    preview: "Bản thử nghiệm",
    allReleases: "Tất cả bản phát hành",
    sums: "Tệp SHA256SUMS",
    noMacIntel: "Chưa có bản cho Mac chip Intel.",
    installGuide: "Hướng dẫn cài đặt",
    unsigned: {
      macos:
        "Bản này chưa được Apple xác thực (notarize). Lần đầu mở: Cài đặt hệ thống › Quyền riêng tư & Bảo mật › Vẫn mở. Nếu không thấy nút này (macOS 15 trở lên), chạy:",
      windows: "Bản này chưa ký số. Nếu SmartScreen chặn: Thông tin thêm → Vẫn chạy.",
    },
  },

  hero: {
    badge: "Bản {version}",
    badgeLink: "xem có gì mới",
    titleA: "Dịch mọi vùng trên màn hình,",
    titleEm: "ngay trên máy bạn",
    lead: "Khoanh một đoạn tài liệu kỹ thuật tiếng Nhật, tiếng Anh — đặc tả, file thiết kế, màn hình hệ thống — FlashTransAI đọc chữ và dịch Việt · Anh · Nhật bằng AI chạy offline. Màn hình của bạn không bao giờ rời khỏi máy.",
    demo: "Xem demo",
  },

  demo: {
    title: "Xem FlashTransAI hoạt động",
    captions: [
      [
        "Đang đọc tài liệu thiết kế tiếng Nhật",
        "Cuộn xuống để xem FlashTransAI dịch một đoạn ngay trên màn hình.",
      ],
      ["Nhấn {hotkey} ở bất cứ đâu", "Kể cả khi tài liệu đang mở toàn màn hình."],
      [
        "Kéo một khung quanh đoạn cần đọc",
        "Chỉ vùng này được đọc — phần còn lại của màn hình không bị chụp.",
      ],
      ["Đọc chữ ngay trên máy", "OCR chạy offline, ảnh màn hình không rời khỏi máy bạn."],
      ["Bản dịch hiện ra dưới vùng chọn", "Cửa sổ nhỏ nằm dưới đoạn văn, không che chữ gốc."],
      [
        "Cuộn tới đoạn kế, bản dịch đổi theo",
        "Không cần bấm gì thêm — FlashTransAI tự theo dõi vùng đã chọn.",
      ],
      [
        "Thêm ngữ cảnh và thuật ngữ dự án",
        "Cho AI biết bạn đang đọc gì: tài liệu thiết kế, đặc tả, log lỗi…",
      ],
    ],
    storyboard: [
      ["Nhấn {hotkey}", "Màn hình mờ đi, sẵn sàng khoanh vùng."],
      ["Khoanh đoạn cần đọc", "Kéo một khung quanh đoạn văn hoặc ô bảng cần dịch."],
      ["Đọc chữ", "App đọc chữ trong vùng mỗi khi nội dung đổi."],
      ["Bản dịch hiện ra", "Cửa sổ nhỏ ngay dưới vùng chọn, cập nhật khi chữ trong vùng đổi."],
    ],
    source: ["在庫一覧画面：検索条件で絞り込む", "登録ボタン：入力内容を確認して保存する"],
    sourceClass: "jp",
    target: [
      "Màn hình danh sách tồn kho: lọc theo điều kiện tìm kiếm",
      "Nút Đăng ký: kiểm tra nội dung đã nhập rồi lưu",
    ],
    pair: "JA → VI",
    aiNote: "Nội dung do AI tạo chỉ mang tính chất tham khảo!",
    ctxTitle: "Ngữ cảnh dịch",
    ctxText: "Hệ thống quản lý kho, tài liệu thiết kế chi tiết — giữ đúng tên màn hình và thuật ngữ.",
    ctxChip: "Tài liệu thiết kế",
  },

  steps: {
    title: "Ba bước, không cần copy – paste",
    sub: "Nhấn phím tắt ở bất cứ đâu, kể cả khi tài liệu hay hệ thống đang mở toàn màn hình.",
    items: [
      ["Khoanh vùng", "Nhấn {hotkey} rồi kéo chuột quanh phần cần dịch."],
      ["Đọc chữ", "App theo dõi vùng đó và đọc chữ mỗi khi nội dung thay đổi."],
      ["Hiện bản dịch", "Bản dịch hiện ngay dưới vùng chọn và tự cập nhật."],
    ],
  },

  features: {
    title: "Làm được gì",
    sub: "Thiết kế cho người Việt học và làm việc với tiếng Nhật, tiếng Anh.",
    soon: "Sắp có",
    items: [
      {
        icon: "region",
        title: "Dịch tài liệu IT tiếng Nhật, tiếng Anh",
        text: "Đặc tả, file thiết kế, màn hình hệ thống, PDF và ảnh không copy được chữ. Khi chữ trong vùng chọn đổi, bản dịch tự cập nhật.",
      },
      {
        icon: "sliders",
        title: "Ngữ cảnh & thuật ngữ",
        text: "Cho AI biết bạn đang xem gì và các thuật ngữ riêng — bản dịch đúng ngữ cảnh hơn.",
      },
      {
        icon: "book",
        title: "Từ điển tiếng Nhật",
        soon: true,
        text: "Furigana, âm Hán Việt, phân tích câu và ngữ pháp, giải thích bằng tiếng Việt.",
      },
      {
        icon: "chip",
        title: "Máy yếu vẫn chạy",
        text: "Chỉ cần CPU. Thư viện gợi ý model hợp với RAM máy bạn.",
      },
      {
        icon: "translate",
        title: "Việt · Anh · Nhật",
        text: "Dịch qua lại giữa 3 ngôn ngữ, tự nhận diện ngôn ngữ nguồn.",
      },
      {
        icon: "monitor",
        title: "macOS · Windows · Linux",
        text: "Một app gọn nhẹ, hỗ trợ nhiều màn hình và màn hình Retina.",
      },
    ],
  },

  audience: {
    title: "Dùng cho ai",
    sub: "Bất cứ khi nào chữ trên màn hình không phải tiếng của bạn.",
    items: [
      [
        "Dân IT làm dự án với Nhật",
        "Đặc tả, file thiết kế (基本設計書, Excel 方眼紙, PDF scan) — giữ đúng thuật ngữ của dự án.",
      ],
      ["Đọc màn hình hệ thống và log lỗi", "Màn hình hệ thống, log lỗi, ảnh chụp mà không copy được chữ."],
      [
        "Ticket, wiki và chat với khách",
        "Backlog, Redmine, Confluence, Slack, Teams: đọc nội dung tiếng Nhật trước khi trả lời.",
      ],
      [
        "Game và video đã tạm dừng",
        "Visual novel, game có hộp thoại chờ bấm phím, hoặc video đã tạm dừng: chữ đứng yên nên bản dịch kịp hiện.",
      ],
    ],
  },

  privacy: {
    title: "Màn hình của bạn không rời khỏi máy",
    text: "Đọc chữ và dịch đều chạy bằng AI trên máy. FlashTransAI chỉ kết nối mạng để tải model và kiểm tra bản cập nhật — không bao giờ gửi ảnh chụp hay chữ trên màn hình.",
    points: [
      "Không cần tài khoản để dùng",
      "Dùng được khi không có mạng",
      "Model có checksum, bản cập nhật có chữ ký số",
    ],
    more: "Đọc chính sách quyền riêng tư",
  },

  compare: {
    title: "FlashTransAI khác dịch online thế nào",
    sub: "So sánh với cách thường làm: chụp màn hình rồi dán vào công cụ dịch trên web.",
    head: ["", "FlashTransAI", "Chụp + dịch online"],
    rows: [
      ["Thao tác", "Khoanh một lần, tự dịch lại khi chữ trong vùng đổi", "Chụp, dán, đọc lại mỗi câu"],
      ["Cần mạng khi dịch", "Không", "Có"],
      ["Nội dung màn hình gửi đi", "Không", "Có"],
      ["Độ trễ", "Không phụ thuộc mạng", "Phụ thuộc mạng và máy chủ"],
      ["Ngữ cảnh & thuật ngữ riêng", "Có", "Tuỳ công cụ"],
    ],
  },

  req: {
    title: "Cấu hình máy",
    sub: "Không cần card đồ hoạ. Sau khi tải model lần đầu, FlashTransAI chạy hoàn toàn offline.",
    minimum: "Tối thiểu",
    recommended: "Khuyến nghị",
    best: "Chất lượng tốt nhất",
    forMin: "Đọc tài liệu kỹ thuật, màn hình hệ thống — dùng model nhẹ {model}.",
    forRec: "Dịch tài liệu, câu dài, có ngữ cảnh — dùng model 4B ({model} / {alt}).",
    labels: { os: "Hệ điều hành", cpu: "CPU", ram: "RAM", disk: "Ổ trống", gpu: "GPU", net: "Mạng" },
    ram: "{ram} GB (model dùng ~{model})",
    diskMin: "{disk} GB",
    diskRec: "{disk} GB, ổ SSD",
    gpu: "Không cần",
    net: "Chỉ khi tải app và model",
    note: "Linux trên Wayland hỗ trợ hạn chế. Máy dưới mức tối thiểu vẫn cài được; Thư viện sẽ gợi ý model phù hợp với máy.",
  },

  faqSection: { title: "Câu hỏi thường gặp", all: "Xem tất cả câu hỏi" },

  final: {
    title: "Bắt đầu dịch trong 2 phút",
    sub: "Tải app, chọn một model gợi ý, khoanh vùng — xong.",
  },

  footer: {
    tagline: "Dịch màn hình offline",
    version: "Phiên bản {version} ({date})",
    legal: "Pháp lý",
    llms: "llms.txt",
  },

  common: {
    updated: "Cập nhật",
    published: "Phát hành",
    readMore: "Đọc tiếp",
    onThisPage: "Trong bài",
    steps: "Các bước",
  },

  download: {
    lead: "Miễn phí, không cần tài khoản. Chọn bản cho máy của bạn — sau khi cài, tải một model gợi ý là dùng được.",
    latest: "Phiên bản {version}, phát hành {date}",
    version: "Phiên bản {version}",
    yourOs: "Bản cho máy của bạn",
    allBuilds: "Tất cả bản tải",
    head: ["Hệ điều hành", "Kiến trúc", "Tệp", "Kích thước", "SHA-256"],
    pending: "Công bố khi phát hành",
    verifyTitle: "Kiểm tra tệp tải về",
    verifyText: "So mã SHA-256 của tệp với bảng trên trước khi cài:",
    install: {
      title: "Cài đặt",
      items: [
        [
          "macOS",
          "Mở tệp .dmg, kéo FlashTransAI vào Applications. Lần đầu mở, cấp quyền Ghi màn hình trong Cài đặt hệ thống.",
        ],
        ["Windows", "Chạy tệp -setup.exe và làm theo hướng dẫn cài đặt."],
        [
          "Linux",
          "Dùng tệp .AppImage (chmod +x rồi chạy) hoặc cài gói .deb. Khuyến nghị phiên làm việc X11.",
        ],
      ],
    },
  },

  whatsNew: {
    lead: "Mọi thay đổi của FlashTransAI, mới nhất ở trên cùng. App tự kiểm tra bản mới và cập nhật có chữ ký số.",
    kinds: { new: "Mới", improved: "Cải thiện", fixed: "Sửa lỗi" },
    released: "Phát hành {date}",
  },

  guidesPage: {
    lead: "Bài hướng dẫn ngắn, làm theo được ngay — từ dịch tài liệu kỹ thuật tiếng Nhật cho dân IT tới chọn model cho máy yếu.",
  },
  helpPage: {
    lead: "Tài liệu tra cứu cho người đã cài app: cài đặt, cấp quyền, chọn model, phím tắt, xử lý sự cố và quyền riêng tư.",
    open: "Mở trang",
    shortcuts: {
      title: "Bảng phím tắt mặc định",
      lead: "Bảng này sinh từ cùng dữ liệu với app. Bạn đổi được các phím trong Cài đặt → Phím tắt.",
      action: "Thao tác",
      mac: "macOS",
      other: "Windows / Linux",
      status: "Mặc định",
      names: {
        select_region: "Chọn vùng dịch (dùng được cả khi app đang ẩn)",
        toggle_translate: "Bật / tạm dừng dịch",
        pinned_regions: "Chuyển nhanh sang vùng đã ghim (vùng 1 đến 9)",
      },
      onAll: "Bật",
      onSome: "Bật trên {on}; tắt trên {off}",
      os: { macos: "macOS", windows: "Windows", linux: "Linux" },
      pinnedNote:
        "Phím chuyển vùng đã ghim ({keys}) mặc định tắt trên Windows: giữ Ctrl và Alt cùng lúc được Windows hiểu là phím AltGr, nên trên nhiều bố cục bàn phím nó gõ ra ký tự như @ # { [. Bạn bật lại được trong Cài đặt → Phím tắt.",
    },
    models: {
      title: "Model dịch trong Thư viện",
      lead: "Số liệu lấy từ danh mục model của app, tính 1 GB = 1000 MB. Thư viện của app tính 1 GB = 1024 MB nên hiện con số nhỏ hơn một chút.",
      model: "Model",
      ram: "RAM cần",
      download: "Dung lượng tải",
      fit: "Phù hợp với",
      use: {
        "qwen3-1.7b-q4km":
          "Nhanh nhất, hợp máy RAM thấp, đoạn ngắn, màn hình hệ thống, câu ngắn. Dịch sang tiếng Nhật còn yếu.",
        "qwen3-4b-2507-q4km": "Dịch tự nhiên hơn, hỗ trợ ngữ cảnh và thuật ngữ. Cho máy có RAM thoải mái.",
        "translategemma-4b-q4km":
          "Dịch sang tiếng Nhật tốt nhất nhóm, nhưng tốn RAM hơn và không dùng ngữ cảnh / thuật ngữ.",
      } as Record<string, string>,
      note: "RAM cần là bộ nhớ khi model đang chạy; dung lượng tải là tổng các file tải về một lần (ổ đĩa cần trống ít nhất bằng số đó).",
    },
  },
  faqPage: { lead: "Câu trả lời ngắn nằm ở câu đầu tiên; phần sau giải thích thêm." },

  facts: {
    lead: "Các dữ kiện dưới đây được viết thành câu ngắn, mỗi câu tự đủ nghĩa, để người đọc và công cụ AI trích dẫn chính xác.",
    whatIs: "Là gì",
    items: {
      os: "FlashTransAI chạy trên macOS {mac} trở lên, Windows {win} (64-bit) trở lên và Linux (Ubuntu {linux} trở lên, X11).",
      languages:
        "FlashTransAI dịch qua lại giữa tiếng Việt, tiếng Anh và tiếng Nhật, tự nhận diện ngôn ngữ nguồn.",
      price: "FlashTransAI miễn phí và không cần tài khoản.",
      pricePaid: "FlashTransAI có giá {price} {currency}.",
      offline:
        "FlashTransAI đọc chữ (OCR) và dịch hoàn toàn trên máy; ảnh và chữ trên màn hình không được gửi lên mạng.",
      network:
        "FlashTransAI chỉ dùng mạng để tải model AI (có kiểm tra checksum) và kiểm tra bản cập nhật có chữ ký số.",
      minimum:
        "Cấu hình tối thiểu của FlashTransAI: CPU {cpu}, {ram} GB RAM, {disk} GB ổ trống, không cần GPU.",
      recommended:
        "Cấu hình khuyến nghị của FlashTransAI: {ram} GB RAM và {disk} GB ổ SSD trống để dùng model dịch 4B.",
      ocrModels: "Model đọc chữ (OCR) của FlashTransAI: {list}.",
      translationModels: "Model dịch của FlashTransAI chạy bằng llama.cpp trên CPU: {list}.",
      version: "Phiên bản mới nhất của FlashTransAI là {version}, phát hành ngày {date}.",
      developer: "FlashTransAI do một nhà phát triển độc lập phát triển, mã nguồn mở theo giấy phép GPL-3.0.",
      updated: "Dữ kiện về FlashTransAI trên trang này được cập nhật ngày {date}.",
    },
  },

  about: {
    /** Date the page text was last reviewed (sitemap lastmod). */
    updated: "2026-12-11",
    lead: "Vì sao có FlashTransAI, những nguyên tắc nó theo đuổi và cách liên hệ.",
    who: "FlashTransAI là dự án cá nhân do một nhà phát triển độc lập xây dựng và duy trì.",
    whoTitle: "Ai làm ra",
    why: {
      title: "Vì sao có FlashTransAI",
      text: "Nhiều người Việt làm IT phải đọc tài liệu tiếng Nhật, tiếng Anh mỗi ngày — đặc tả, file thiết kế, màn hình hệ thống — mà chữ thường nằm trong ảnh, PDF hay phần mềm không chép ra được. FlashTransAI ra đời để đọc và dịch những vùng chữ đó ngay trên màn hình.",
    },
    principles: {
      title: "Nguyên tắc",
      offline: {
        title: "Chạy offline",
        text: "Theo mặc định, đọc chữ và dịch chạy ngay trên máy bạn; lần đầu cần mạng để tải model.",
      },
      cpu: {
        title: "Chạy bằng CPU",
        text: "Không cần GPU; máy {ram} GB RAM vẫn dùng được.",
      },
      privacy: {
        title: "Nội dung màn hình ở lại trên máy",
        text: "Theo mặc định, ảnh chụp, chữ trên màn hình và bản dịch không rời khỏi máy. Khi nào app dùng mạng và gửi gì được nêu trong {privacy}.",
        link: "Chính sách quyền riêng tư",
      },
    },
    openSource: {
      title: "Mã nguồn mở",
      text: "FlashTransAI là phần mềm mã nguồn mở theo giấy phép GPL-3.0. Xem mã nguồn trên {repo}; nội dung giấy phép ở {license}.",
      repo: "kho GitHub",
      license: "trang GNU GPL-3.0",
    },
    contact: {
      title: "Liên hệ",
      text: "Góp ý, báo lỗi hay câu hỏi: mở một issue trên {issues}.",
      issues: "GitHub issues",
    },
  },

  licensesPage: {
    lead: "FlashTransAI dùng dữ liệu, thư viện và model AI của bên thứ ba. Mỗi nguồn giữ giấy phép riêng; FlashTransAI không tuyên bố bản quyền với dữ liệu đó.",
    dataTitle: "Dữ liệu từ điển tiếng Nhật",
    dataNote:
      "Dùng cho tính năng Từ điển (sắp có). Gói dữ liệu là tệp riêng, tải qua Thư viện, theo giấy phép CC BY-SA 4.0; dữ liệu đã được chuyển đổi và bổ sung bởi FlashTransAI.",
    modelsTitle: "Model AI",
    modelsNote: "Model được tải về máy khi bạn chọn trong Thư viện; mỗi model theo giấy phép của tác giả.",
    head: ["Nguồn", "Dùng cho", "Giấy phép", "Tác giả / nguồn"],
    excludedTitle: "Dữ liệu không dùng",
    excluded:
      "Mã SKIP và các trường của người đóng góp riêng trong KANJIDIC2, nghĩa không phải tiếng Anh trong JMdict, các trường bên thứ ba của Unihan và âm thanh của Tatoeba không được đưa vào gói dữ liệu.",
  },
};

export type UI = typeof vi;

const en: UI = {
  meta: {
    home: {
      title: "FlashTransAI — Offline screen translator: JA, EN, VI",
      description:
        "Translate Japanese and English technical documents for IT work: specs, design files, system screens. AI runs offline, free, works on modest PCs.",
      h1: "Translate any part of your screen, right on your computer",
    },
    download: {
      title: "Download FlashTransAI for macOS, Windows, Linux",
      description:
        "Download FlashTransAI for free for macOS (Apple Silicon), Windows and Linux, with file sizes, SHA-256 checksums and system requirements.",
      h1: "Download FlashTransAI",
    },
    whatsNew: {
      title: "What's new in FlashTransAI — release notes",
      description:
        "FlashTransAI release notes: new features, improvements and bug fixes in every version, with the most recent release listed first.",
      h1: "What's new",
    },
    guides: {
      title: "FlashTransAI guides — IT documents, models, games",
      description:
        "Guides to translate Japanese specs and technical documents for IT teams, pick an offline AI model for a low-end PC, and use it with games and subtitles.",
      h1: "Guides",
    },
    faq: {
      title: "FlashTransAI — frequently asked questions",
      description:
        "Quick answers about FlashTransAI: is it free, does it run without a GPU, does it need the internet, and which languages it translates.",
      h1: "Frequently asked questions",
    },
    facts: {
      title: "What is FlashTransAI — product facts",
      description:
        "Short facts about FlashTransAI: what it is, supported systems, languages, price, offline use, minimum requirements, AI models and developer.",
      h1: "What is FlashTransAI — facts",
    },
    about: {
      title: "About FlashTransAI — why it exists and its principles",
      description:
        "FlashTransAI is an open-source project by an independent developer. It translates Japanese and English IT documents on your screen, offline on your computer.",
      h1: "About us",
    },
    privacy: {
      title: "Privacy policy — FlashTransAI",
      description:
        "FlashTransAI reads and translates text entirely on your computer. Screenshots, on-screen text and translations are never sent over the network.",
      h1: "Privacy policy",
    },
    terms: {
      title: "Terms of use — FlashTransAI",
      description:
        "Terms of use for the FlashTransAI app and website: free use, AI-generated translations are for reference only, and limitation of liability.",
      h1: "Terms of use",
    },
    help: {
      title: "FlashTransAI Help — install, permissions, fixes",
      description:
        "FlashTransAI reference: install by operating system, permissions, choosing a model, keyboard shortcuts, troubleshooting and what the app uses the network for.",
      h1: "Help",
    },
    licenses: {
      title: "Data sources & licenses — FlashTransAI",
      description:
        "Third-party dictionary data, libraries and AI models used by FlashTransAI, with their licenses, authors and links to the original sources.",
      h1: "Data sources & licenses",
    },
  },

  nav: {
    main: "Main",
    features: "Features",
    guides: "Guides",
    whatsNew: "What's new",
    faq: "FAQ",
    help: "Help",
    language: "Language",
    download: "Free download",
    home: "Home",
    skip: "Skip to content",
    toDark: "Switch to dark theme",
    toLight: "Switch to light theme",
    source: "Source code on GitHub",
  },

  dl: {
    for: "Download for",
    alsoFor: "Also for",
    seeAll: "All downloads",
    perks: ["Free", "No GPU needed", "From {ram} GB RAM"],
    comingSoon: "Coming soon",
    soonFor: "{os} · Coming soon",
    preview: "Preview build",
    allReleases: "All releases",
    sums: "SHA256SUMS file",
    noMacIntel: "No build for Intel Macs yet.",
    installGuide: "Install guide",
    unsigned: {
      macos:
        "This build is not notarized by Apple. First time you open it: System Settings › Privacy & Security › Open Anyway. If you do not see that button (macOS 15 and later), run:",
      windows: "This build is not code-signed. If SmartScreen blocks it: More info → Run anyway.",
    },
  },

  hero: {
    badge: "Version {version}",
    badgeLink: "see what's new",
    titleA: "Translate any part of your screen,",
    titleEm: "right on your computer",
    lead: "Select a passage of a Japanese or English technical document — specs, design files, system screens — and FlashTransAI reads the text and translates Japanese · English · Vietnamese with AI that runs offline. Your screen never leaves your computer.",
    demo: "Watch the demo",
  },

  demo: {
    title: "See FlashTransAI in action",
    captions: [
      [
        "Reading a Japanese design document",
        "Scroll down to watch FlashTransAI translate a passage right on screen.",
      ],
      ["Press {hotkey} anywhere", "Even when the document is open full screen."],
      [
        "Drag a frame around the passage",
        "Only this region is read — the rest of your screen is never captured.",
      ],
      ["Text is read on your computer", "OCR runs offline; the screenshot never leaves your machine."],
      [
        "The translation appears below the selection",
        "A small window sits below the passage without covering the original text.",
      ],
      [
        "Scroll to the next passage, the translation follows",
        "Nothing else to click — FlashTransAI keeps watching the region.",
      ],
      [
        "Add context and glossary for your project",
        "Tell the AI what you are reading: design documents, specs, error logs…",
      ],
    ],
    storyboard: [
      ["Press {hotkey}", "The screen dims, ready for you to select a region."],
      ["Frame the passage", "Drag a box around the paragraph or table cell you want translated."],
      ["Read the text", "The app reads the region whenever its content changes."],
      [
        "See the translation",
        "A small window right below the selection, refreshed when the text in the region changes.",
      ],
    ],
    source: ["在庫一覧画面：検索条件で絞り込む", "登録ボタン：入力内容を確認して保存する"],
    sourceClass: "jp",
    target: ["Stock list screen: filter by search conditions", "Register button: check the input, then save"],
    pair: "JA → EN",
    aiNote: "AI-generated content is for reference only!",
    ctxTitle: "Translation context",
    ctxText: "Warehouse system, detailed design document — keep screen names and terms consistent.",
    ctxChip: "Design document",
  },

  steps: {
    title: "Three steps, no copy and paste",
    sub: "Press the shortcut anywhere, even when a document or system is open full screen.",
    items: [
      ["Select a region", "Press {hotkey} and drag around what you want translated."],
      ["Read the text", "The app watches that region and reads the text whenever it changes."],
      ["See the translation", "The translation appears right below the region and keeps updating."],
    ],
  },

  features: {
    title: "What it does",
    sub: "Built for people who read, study and work across Japanese, English and Vietnamese.",
    soon: "Coming soon",
    items: [
      {
        icon: "region",
        title: "IT document translation",
        text: "Specs, design files, system screens, and PDFs or images whose text cannot be copied. When the text in the region changes, the translation refreshes.",
      },
      {
        icon: "sliders",
        title: "Context & glossary",
        text: "Tell the AI what you are watching and your own terms — translations fit the context better.",
      },
      {
        icon: "book",
        title: "Japanese dictionary",
        soon: true,
        text: "Furigana, Sino-Vietnamese readings, sentence and grammar breakdowns explained in your language.",
      },
      {
        icon: "chip",
        title: "Runs on modest PCs",
        text: "CPU only. The Library suggests models that fit your computer's RAM.",
      },
      {
        icon: "translate",
        title: "Vietnamese · English · Japanese",
        text: "Translate in any direction between the 3 languages; the source language is detected automatically.",
      },
      {
        icon: "monitor",
        title: "macOS · Windows · Linux",
        text: "A lightweight app with multi-monitor and Retina display support.",
      },
    ],
  },

  audience: {
    title: "Who it's for",
    sub: "Whenever the text on your screen is not in your language.",
    items: [
      [
        "IT teams working with Japan",
        "Specs and design files (basic and detailed design documents, grid-style Excel sheets, scanned PDFs) — keeping your project's terminology.",
      ],
      [
        "Reading system screens and error logs",
        "System screens, error logs and screenshots where text cannot be copied.",
      ],
      [
        "Tickets, wikis and client chat",
        "Backlog, Redmine, Confluence, Slack or Teams in Japanese: read the message before you reply.",
      ],
      [
        "Games and paused video",
        "Visual novels, games whose dialogue boxes wait for a key press, or a video you have paused: the text holds still, so the translation can catch up.",
      ],
    ],
  },

  privacy: {
    title: "Your screen never leaves your computer",
    text: "Text recognition and translation both run with AI on your machine. FlashTransAI only goes online to download models and check for updates — it never sends screenshots or on-screen text.",
    points: [
      "No account needed",
      "Works without an internet connection",
      "Checksummed models, digitally signed updates",
    ],
    more: "Read the privacy policy",
  },

  compare: {
    title: "How FlashTransAI differs from online translation",
    sub: "Compared with the usual workflow: take a screenshot, then paste it into a web translator.",
    head: ["", "FlashTransAI", "Screenshot + online translator"],
    rows: [
      [
        "Workflow",
        "Select once, re-translates when the text in the area changes",
        "Capture, paste and re-read every line",
      ],
      ["Internet needed to translate", "No", "Yes"],
      ["Screen content sent out", "No", "Yes"],
      ["Latency", "Independent of your connection", "Depends on network and servers"],
      ["Custom context & glossary", "Yes", "Depends on the tool"],
    ],
  },

  req: {
    title: "System requirements",
    sub: "No graphics card needed. After the first model download, FlashTransAI runs fully offline.",
    minimum: "Minimum",
    recommended: "Recommended",
    best: "Best quality",
    forMin: "Reading technical documents and system screens — uses the light {model} model.",
    forRec: "Documents, long sentences, with context — uses a 4B model ({model} / {alt}).",
    labels: { os: "Operating system", cpu: "CPU", ram: "RAM", disk: "Free disk", gpu: "GPU", net: "Network" },
    ram: "{ram} GB (model uses ~{model})",
    diskMin: "{disk} GB",
    diskRec: "{disk} GB, SSD",
    gpu: "Not needed",
    net: "Only to download the app and models",
    note: "Linux on Wayland has limited support. Computers below the minimum can still install it; the Library suggests a model that fits.",
  },

  faqSection: { title: "Frequently asked questions", all: "See all questions" },

  final: {
    title: "Start translating in 2 minutes",
    sub: "Download the app, pick a suggested model, select a region — done.",
  },

  footer: {
    tagline: "Offline screen translation",
    version: "Version {version} ({date})",
    legal: "Legal",
    llms: "llms.txt",
  },

  common: {
    updated: "Updated",
    published: "Published",
    readMore: "Read more",
    onThisPage: "On this page",
    steps: "Steps",
  },

  download: {
    lead: "Free, no account needed. Pick the build for your computer — after installing, download a suggested model and you are ready.",
    latest: "Version {version}, released {date}",
    version: "Version {version}",
    yourOs: "Build for your computer",
    allBuilds: "All downloads",
    head: ["Operating system", "Architecture", "File", "Size", "SHA-256"],
    pending: "Published at release",
    verifyTitle: "Verify your download",
    verifyText: "Compare the file's SHA-256 with the table above before installing:",
    install: {
      title: "Installation",
      items: [
        [
          "macOS",
          "Open the .dmg and drag FlashTransAI into Applications. On first launch, allow Screen Recording in System Settings.",
        ],
        ["Windows", "Run the -setup.exe file and follow the installer steps."],
        [
          "Linux",
          "Use the .AppImage (chmod +x, then run it) or install the .deb package. An X11 session is recommended.",
        ],
      ],
    },
  },

  whatsNew: {
    lead: "Every FlashTransAI change, newest first. The app checks for new versions itself and installs digitally signed updates.",
    kinds: { new: "New", improved: "Improved", fixed: "Fixed" },
    released: "Released {date}",
  },

  guidesPage: {
    lead: "Short, practical guides — from translating Japanese technical documents for IT work to choosing a model for a low-end PC.",
  },
  helpPage: {
    lead: "Reference for people who have installed the app: install, permissions, choosing a model, shortcuts, troubleshooting and privacy.",
    open: "Open page",
    shortcuts: {
      title: "Default shortcuts table",
      lead: "This table is generated from the same data as the app. You can change the keys in Settings → Shortcuts.",
      action: "Action",
      mac: "macOS",
      other: "Windows / Linux",
      status: "Default",
      names: {
        select_region: "Select a region to translate (works even when the app is hidden)",
        toggle_translate: "Start / pause translating",
        pinned_regions: "Jump to a pinned region (regions 1 to 9)",
      },
      onAll: "On",
      onSome: "On for {on}; off for {off}",
      os: { macos: "macOS", windows: "Windows", linux: "Linux" },
      pinnedNote:
        "The pinned-region keys ({keys}) are off by default on Windows: holding Ctrl and Alt together is read by Windows as the AltGr key, so on many keyboard layouts it types characters such as @ # { [. You can turn them back on in Settings → Shortcuts.",
    },
    models: {
      title: "Translation models in the Library",
      lead: "The figures come from the app's model catalog and count 1 GB as 1000 MB. The app's Library counts 1 GB as 1024 MB, so it shows slightly smaller numbers.",
      model: "Model",
      ram: "RAM needed",
      download: "Download size",
      fit: "Best for",
      use: {
        "qwen3-1.7b-q4km":
          "Fastest, suits low-RAM PCs, short passages, system screens and short sentences. Weaker when translating into Japanese.",
        "qwen3-4b-2507-q4km":
          "More natural translations, supports context and glossary. For PCs with plenty of RAM.",
        "translategemma-4b-q4km":
          "Best into Japanese of the three, but uses more RAM and ignores context / glossary.",
      } as Record<string, string>,
      note: "RAM needed is the memory while the model runs; download size is the total of the files fetched once (free disk space should be at least that much).",
    },
  },
  faqPage: { lead: "The short answer is always the first sentence; the rest explains." },

  facts: {
    lead: "The facts below are written as short, self-contained sentences so that readers and AI tools can quote them accurately.",
    whatIs: "What it is",
    items: {
      os: "FlashTransAI runs on macOS {mac} or later, Windows {win} (64-bit) or later, and Linux (Ubuntu {linux} or later, X11).",
      languages:
        "FlashTransAI translates between Vietnamese, English and Japanese in any direction and detects the source language automatically.",
      price: "FlashTransAI is free and does not require an account.",
      pricePaid: "FlashTransAI costs {price} {currency}.",
      offline:
        "FlashTransAI performs text recognition (OCR) and translation entirely on the computer; screenshots and on-screen text are never sent over the network.",
      network:
        "FlashTransAI only uses the network to download AI models (checksum-verified) and to check for digitally signed updates.",
      minimum:
        "FlashTransAI minimum requirements: CPU {cpu}, {ram} GB RAM, {disk} GB free disk space, no GPU.",
      recommended:
        "FlashTransAI recommended setup: {ram} GB RAM and {disk} GB of free SSD space for the 4B translation models.",
      ocrModels: "FlashTransAI text recognition (OCR) engines: {list}.",
      translationModels: "FlashTransAI translation models run on the CPU with llama.cpp: {list}.",
      version: "The latest FlashTransAI version is {version}, released on {date}.",
      developer:
        "FlashTransAI is developed by an independent developer and is open source under the GPL-3.0 license.",
      updated: "These FlashTransAI facts were last updated on {date}.",
    },
  },

  about: {
    /** Date the page text was last reviewed (sitemap lastmod). */
    updated: "2026-12-11",
    lead: "Why FlashTransAI exists, the principles it follows and how to get in touch.",
    who: "FlashTransAI is a personal project built and maintained by an independent developer.",
    whoTitle: "Who makes it",
    why: {
      title: "Why FlashTransAI exists",
      text: "Many IT people read Japanese and English documents every day — specifications, design files, system screens — where the text sits inside images, PDFs or software that does not let you copy it. FlashTransAI exists to read and translate those regions of text right on the screen.",
    },
    principles: {
      title: "Principles",
      offline: {
        title: "Runs offline",
        text: "By default, reading text and translating run right on your computer; the first run needs the network to download a model.",
      },
      cpu: {
        title: "Runs on the CPU",
        text: "No GPU needed; a computer with {ram} GB of RAM is enough.",
      },
      privacy: {
        title: "Screen content stays on your computer",
        text: "By default, screenshots, on-screen text and translations do not leave your computer. When the app uses the network and what it sends is described in the {privacy}.",
        link: "Privacy Policy",
      },
    },
    openSource: {
      title: "Open source",
      text: "FlashTransAI is open-source software under the GPL-3.0 license. Read the source code on the {repo}; the license text is on the {license}.",
      repo: "GitHub repository",
      license: "GNU GPL-3.0 page",
    },
    contact: {
      title: "Contact",
      text: "Feedback, bug reports or questions: open an issue on {issues}.",
      issues: "GitHub issues",
    },
  },

  licensesPage: {
    lead: "FlashTransAI uses third-party data, libraries and AI models. Each source keeps its own license; FlashTransAI claims no copyright over that data.",
    dataTitle: "Japanese dictionary data",
    dataNote:
      "Used by the Dictionary feature (coming soon). The data pack is a separate file downloaded from the Library under CC BY-SA 4.0; the data was converted and extended by FlashTransAI.",
    modelsTitle: "AI models",
    modelsNote:
      "Models are downloaded to your computer when you choose them in the Library; each follows its author's license.",
    head: ["Source", "Used for", "License", "Author / source"],
    excludedTitle: "Data we do not use",
    excluded:
      "SKIP codes and privately contributed fields of KANJIDIC2, non-English glosses of JMdict, third-party Unihan fields and Tatoeba audio are not included in the data pack.",
  },
};

const ja: UI = {
  meta: {
    home: {
      title: "FlashTransAI — 画面をオフライン翻訳（日・英・越）",
      description:
        "仕様書や設計書など日本語・英語の技術資料を、画面上で範囲を選ぶだけで翻訳。AI はパソコン上でオフライン動作し、無料で、性能の低い PC でも使えます。",
      h1: "画面のどこでも翻訳、あなたのパソコンの中で",
    },
    download: {
      title: "FlashTransAI ダウンロード（macOS・Windows・Linux）",
      description:
        "FlashTransAI を無料でダウンロード。macOS（Apple Silicon）、Windows、Linux に対応。ファイルサイズ、SHA-256 チェックサム、必要なスペックも掲載しています。",
      h1: "FlashTransAI をダウンロード",
    },
    whatsNew: {
      title: "FlashTransAI の新機能 — リリースノート",
      description:
        "FlashTransAI のリリースノート。各バージョンの新機能・改善点・修正されたバグを、最新のリリースから順に掲載しています。アプリは自動で新しい版を確認します。",
      h1: "新機能",
    },
    guides: {
      title: "FlashTransAI ガイド — IT 資料・モデル選び・ゲーム",
      description:
        "日本語の仕様書や技術資料を IT チーム向けに翻訳する方法、低スペック PC に合ったオフライン AI モデルの選び方、ゲームや字幕での使い方を解説します。",
      h1: "ガイド",
    },
    faq: {
      title: "FlashTransAI よくある質問",
      description:
        "FlashTransAI についての簡潔な回答。無料かどうか、GPU なしで動くか、インターネット接続が必要か、どの言語を翻訳できるかなどをまとめています。",
      h1: "よくある質問",
    },
    facts: {
      title: "FlashTransAI とは — 製品ファクト",
      description:
        "FlashTransAI の要点を短くまとめたファクト集。製品の概要、対応 OS、言語、価格、オフライン動作、最小スペック、使用する AI モデル、開発者を掲載。",
      h1: "FlashTransAI とは — ファクト",
    },
    about: {
      title: "FlashTransAI について — 目的と原則",
      description:
        "FlashTransAI は個人開発者によるオープンソースのプロジェクトです。日本語・英語の IT 資料を、画面上でそのままオフラインで翻訳できます。ソースコードは GPL-3.0 で公開しています。",
      h1: "FlashTransAI について",
    },
    privacy: {
      title: "プライバシーポリシー — FlashTransAI",
      description:
        "FlashTransAI は文字の読み取りと翻訳をすべてパソコン上で行います。スクリーンショット、画面上の文字、翻訳結果がネットワークに送信されることはありません。",
      h1: "プライバシーポリシー",
    },
    terms: {
      title: "利用規約 — FlashTransAI",
      description:
        "FlashTransAI アプリとウェブサイトの利用規約。無料での利用、AI が生成した翻訳は参考情報であること、責任の制限などについて定めています。",
      h1: "利用規約",
    },
    help: {
      title: "FlashTransAI ヘルプ — 導入・権限・トラブル解決",
      description:
        "FlashTransAI のリファレンス：OS 別のインストール、権限の設定、モデルの選び方、ショートカット一覧、トラブル解決、アプリが通信を使う場面。",
      h1: "ヘルプ",
    },
    licenses: {
      title: "データソースとライセンス — FlashTransAI",
      description:
        "FlashTransAI が利用する第三者の辞書データ、ライブラリ、AI モデルの一覧。それぞれのライセンス、作者、元のソースへのリンクを掲載しています。",
      h1: "データソースとライセンス",
    },
  },

  nav: {
    main: "メイン",
    features: "機能",
    guides: "ガイド",
    whatsNew: "新機能",
    faq: "よくある質問",
    help: "ヘルプ",
    language: "言語",
    download: "無料ダウンロード",
    home: "ホーム",
    skip: "本文へスキップ",
    toDark: "ダークテーマに切り替え",
    toLight: "ライトテーマに切り替え",
    source: "GitHub のソースコード",
  },

  dl: {
    for: "ダウンロード：",
    alsoFor: "ほかの OS：",
    seeAll: "すべてのダウンロード",
    perks: ["無料", "GPU 不要", "RAM {ram} GB から"],
    comingSoon: "近日公開",
    soonFor: "{os}・近日公開",
    preview: "プレビュー版",
    allReleases: "すべてのリリース",
    sums: "SHA256SUMS ファイル",
    noMacIntel: "Intel 搭載 Mac 向けのビルドはまだありません。",
    installGuide: "インストール手順",
    unsigned: {
      macos:
        "このビルドは Apple の公証を受けていません。初回起動時: システム設定 › プライバシーとセキュリティ › このまま開く。このボタンが表示されない場合（macOS 15 以降）は、次を実行します:",
      windows: "このビルドはコード署名されていません。SmartScreen が止めた場合: 「詳細情報」→「実行」。",
    },
  },

  hero: {
    badge: "バージョン {version}",
    badgeLink: "新機能を見る",
    titleA: "画面のどこでも翻訳、",
    titleEm: "あなたのパソコンの中で",
    lead: "仕様書や設計書、システム画面など日本語・英語の技術資料を範囲選択するだけ。FlashTransAI が文字を読み取り、オフラインで動く AI で日本語・英語・ベトナム語に翻訳します。画面の内容がパソコンの外に出ることはありません。",
    demo: "デモを見る",
  },

  demo: {
    title: "FlashTransAI の動きを見る",
    captions: [
      [
        "英語の設計書を読んでいます",
        "スクロールすると、FlashTransAI が画面上でそのまま翻訳する様子が見られます。",
      ],
      ["どこでも {hotkey} を押す", "資料を全画面で開いているときでも使えます。"],
      ["段落を枠で囲む", "読み取るのはこの範囲だけ。画面のほかの部分はキャプチャされません。"],
      ["文字はパソコン上で読み取り", "OCR はオフラインで動作し、スクリーンショットは外部に出ません。"],
      ["選択範囲のすぐ下に翻訳が表示", "小さなウィンドウが段落の下に表示され、元の文字を隠しません。"],
      ["次の段落へスクロールすると翻訳も変わる", "追加の操作は不要。FlashTransAI が選んだ範囲を見続けます。"],
      [
        "コンテキストと用語集を追加",
        "設計書、仕様書、エラーログなど、何を読んでいるかを AI に伝えられます。",
      ],
    ],
    storyboard: [
      ["{hotkey} を押す", "画面が暗くなり、範囲を選べる状態になります。"],
      ["段落を囲む", "翻訳したい段落や表のセルの周りに枠をドラッグします。"],
      ["文字を読み取る", "範囲の内容が変わるたびにアプリが文字を読み取ります。"],
      [
        "翻訳が表示される",
        "選択範囲のすぐ下の小さなウィンドウに表示され、範囲内の文字が変わると更新されます。",
      ],
    ],
    source: ["Stock list screen: filter by search conditions", "Register button: check the input, then save"],
    sourceClass: "",
    target: ["在庫一覧画面：検索条件で絞り込む", "登録ボタン：入力内容を確認して保存する"],
    pair: "EN → JA",
    aiNote: "AI が生成した内容は参考情報です。",
    ctxTitle: "翻訳コンテキスト",
    ctxText: "在庫管理システムの詳細設計書 — 画面名と用語を統一して訳す。",
    ctxChip: "設計書",
  },

  steps: {
    title: "3 ステップ、コピー＆ペースト不要",
    sub: "資料やシステム画面を全画面で開いているときでも、どこでもショートカットを押すだけ。",
    items: [
      ["範囲を選ぶ", "{hotkey} を押して、翻訳したい部分をドラッグで囲みます。"],
      ["文字を読み取る", "アプリがその範囲を見守り、内容が変わるたびに文字を読み取ります。"],
      ["翻訳を表示", "選んだ範囲のすぐ下に翻訳が表示され、自動で更新されます。"],
    ],
  },

  features: {
    title: "できること",
    sub: "日本語・英語・ベトナム語をまたいで読み、学び、働く人のために。",
    soon: "近日公開",
    items: [
      {
        icon: "region",
        title: "IT 資料の翻訳",
        text: "仕様書、設計書、システム画面、コピーできない PDF や画像の資料。範囲内の文字が変わると、翻訳も自動で更新されます。",
      },
      {
        icon: "sliders",
        title: "コンテキストと用語集",
        text: "何を見ているか、独自の用語を AI に伝えれば、文脈に合った翻訳になります。",
      },
      {
        icon: "book",
        title: "日本語辞書",
        soon: true,
        text: "ふりがな、漢越音、文の構造と文法の解説をベトナム語で。",
      },
      {
        icon: "chip",
        title: "低スペック PC でも動作",
        text: "CPU だけで動きます。ライブラリがパソコンの RAM に合うモデルを提案します。",
      },
      {
        icon: "translate",
        title: "ベトナム語・英語・日本語",
        text: "3 言語の間を自由に翻訳。原文の言語は自動で判別します。",
      },
      {
        icon: "monitor",
        title: "macOS・Windows・Linux",
        text: "軽量なアプリ。マルチモニターと Retina ディスプレイに対応。",
      },
    ],
  },

  audience: {
    title: "こんな人に",
    sub: "画面の文字が自分の言語ではないとき、いつでも。",
    items: [
      [
        "日本と働く IT エンジニア",
        "日本語の仕様書、設計書（基本設計書・詳細設計書、Excel 方眼紙、スキャン PDF）を、プロジェクトの用語のまま翻訳。",
      ],
      [
        "システム画面とエラーログを読む人",
        "文字をコピーできないシステム画面、エラーログ、スクリーンショット。",
      ],
      [
        "チケット・Wiki・顧客とのチャット",
        "Backlog、Redmine、Confluence、Slack、Teams の日本語を、返信する前にまず読めます。",
      ],
      [
        "ゲームや一時停止した動画",
        "キー入力を待つ会話ウィンドウのゲームやノベルゲーム、一時停止した動画。文字が動かないので、翻訳が追いつきます。",
      ],
    ],
  },

  privacy: {
    title: "画面の内容はパソコンの外に出ません",
    text: "文字の読み取りも翻訳も、パソコン上の AI で行います。FlashTransAI がネットに接続するのは、モデルのダウンロードとアップデートの確認だけ。スクリーンショットや画面の文字を送信することはありません。",
    points: [
      "アカウント不要",
      "インターネットなしで使える",
      "モデルはチェックサム検証、アップデートはデジタル署名付き",
    ],
    more: "プライバシーポリシーを読む",
  },

  compare: {
    title: "オンライン翻訳との違い",
    sub: "よくある方法（スクリーンショットを撮ってウェブ翻訳に貼り付ける）との比較です。",
    head: ["", "FlashTransAI", "スクショ＋オンライン翻訳"],
    rows: [
      ["操作", "一度囲めば、範囲内の文字が変わると翻訳し直す", "毎回撮影して貼り付け、読み直す"],
      ["翻訳時のネット接続", "不要", "必要"],
      ["画面の内容の送信", "なし", "あり"],
      ["遅延", "回線速度に左右されない", "ネットワークとサーバーに依存"],
      ["独自のコンテキストと用語集", "あり", "ツールによる"],
    ],
  },

  req: {
    title: "動作環境",
    sub: "グラフィックカードは不要。最初にモデルをダウンロードした後は、完全にオフラインで動作します。",
    minimum: "最小",
    recommended: "推奨",
    best: "最高品質",
    forMin: "技術資料やシステム画面の読み取りに — 軽量モデル {model} を使用。",
    forRec: "資料や長文、コンテキスト付きの翻訳に — 4B モデル（{model} / {alt}）を使用。",
    labels: { os: "OS", cpu: "CPU", ram: "RAM", disk: "空き容量", gpu: "GPU", net: "ネットワーク" },
    ram: "{ram} GB（モデルが約 {model} を使用）",
    diskMin: "{disk} GB",
    diskRec: "{disk} GB、SSD",
    gpu: "不要",
    net: "アプリとモデルのダウンロード時のみ",
    note: "Wayland 上の Linux は一部機能に制限があります。最小要件を下回る PC でもインストールでき、ライブラリが合うモデルを提案します。",
  },

  faqSection: { title: "よくある質問", all: "すべての質問を見る" },

  final: {
    title: "2 分で翻訳を始めよう",
    sub: "アプリをダウンロードし、おすすめのモデルを選び、範囲を囲むだけ。",
  },

  footer: {
    tagline: "オフライン画面翻訳",
    version: "バージョン {version}（{date}）",
    legal: "法的情報",
    llms: "llms.txt",
  },

  common: {
    updated: "更新日",
    published: "公開日",
    readMore: "続きを読む",
    onThisPage: "この記事の内容",
    steps: "手順",
  },

  download: {
    lead: "無料、アカウント不要。お使いのパソコン用のビルドを選んでください。インストール後、おすすめのモデルをダウンロードすればすぐに使えます。",
    latest: "バージョン {version}（{date} リリース）",
    version: "バージョン {version}",
    yourOs: "お使いのパソコン用",
    allBuilds: "すべてのダウンロード",
    head: ["OS", "アーキテクチャ", "ファイル", "サイズ", "SHA-256"],
    pending: "リリース時に公開",
    verifyTitle: "ダウンロードしたファイルの確認",
    verifyText: "インストール前に、ファイルの SHA-256 を上の表と照合してください：",
    install: {
      title: "インストール",
      items: [
        [
          "macOS",
          ".dmg を開き、FlashTransAI をアプリケーションフォルダにドラッグします。初回起動時に、システム設定で「画面収録」を許可してください。",
        ],
        ["Windows", "-setup.exe を実行し、インストーラーの手順に従います。"],
        [
          "Linux",
          ".AppImage（chmod +x してから実行）を使うか、.deb パッケージをインストールします。X11 セッションを推奨します。",
        ],
      ],
    },
  },

  whatsNew: {
    lead: "FlashTransAI のすべての変更を新しい順に掲載。アプリは新しいバージョンを自動で確認し、デジタル署名付きのアップデートを適用します。",
    kinds: { new: "新機能", improved: "改善", fixed: "修正" },
    released: "{date} リリース",
  },

  guidesPage: {
    lead: "すぐに試せる短いガイド。IT 向けの日本語の技術資料の翻訳から、低スペック PC 向けのモデル選びまで。",
  },
  helpPage: {
    lead: "アプリをインストールした方向けのリファレンス：インストール、権限、モデルの選び方、ショートカット、トラブル解決、プライバシー。",
    open: "ページを開く",
    shortcuts: {
      title: "既定のショートカット一覧",
      lead: "この表はアプリと同じデータから生成されています。キーは「設定 → ショートカット」で変更できます。",
      action: "操作",
      mac: "macOS",
      other: "Windows / Linux",
      status: "既定",
      names: {
        select_region: "翻訳する範囲を選ぶ（アプリが非表示でも使えます）",
        toggle_translate: "翻訳の開始 / 一時停止",
        pinned_regions: "ピン留めした範囲に切り替え（範囲 1〜9）",
      },
      onAll: "オン",
      onSome: "{on} ではオン、{off} ではオフ",
      os: { macos: "macOS", windows: "Windows", linux: "Linux" },
      pinnedNote:
        "ピン留め範囲のキー（{keys}）は Windows では既定でオフです。Windows では Ctrl と Alt の同時押しが AltGr キーとして扱われ、多くのキーボード配列で @ # { [ などの文字が入力されてしまうためです。「設定 → ショートカット」でオンに戻せます。",
    },
    models: {
      title: "ライブラリの翻訳モデル",
      lead: "数値はアプリのモデルカタログのもので、1 GB = 1000 MB で計算しています。アプリのライブラリは 1 GB = 1024 MB で計算するため、やや小さい値で表示されます。",
      model: "モデル",
      ram: "必要な RAM",
      download: "ダウンロードサイズ",
      fit: "向いている用途",
      use: {
        "qwen3-1.7b-q4km":
          "最速で、RAM が少ない PC・短い段落・システム画面・短い文に向きます。日本語への翻訳はやや弱めです。",
        "qwen3-4b-2507-q4km": "より自然な翻訳で、コンテキストと用語集に対応。RAM に余裕のある PC 向けです。",
        "translategemma-4b-q4km":
          "3 つの中で日本語への翻訳が最も得意ですが、RAM を多く使い、コンテキスト・用語集は使えません。",
      } as Record<string, string>,
      note: "必要な RAM はモデル実行中のメモリ量、ダウンロードサイズは一度に取得するファイルの合計です（空きディスク容量はそれ以上が必要です）。",
    },
  },
  faqPage: { lead: "最初の一文が簡潔な答えです。続く部分で詳しく説明します。" },

  facts: {
    lead: "以下のファクトは、読者や AI ツールが正確に引用できるよう、それぞれ単独で意味が通じる短い文で書かれています。",
    whatIs: "概要",
    items: {
      os: "FlashTransAI は macOS {mac} 以降、Windows {win}（64 ビット）以降、Linux（Ubuntu {linux} 以降、X11）で動作します。",
      languages:
        "FlashTransAI はベトナム語・英語・日本語の間を双方向に翻訳し、原文の言語を自動で判別します。",
      price: "FlashTransAI は無料で、アカウントは不要です。",
      pricePaid: "FlashTransAI の価格は {price} {currency} です。",
      offline:
        "FlashTransAI は文字認識（OCR）と翻訳をすべてパソコン上で行い、スクリーンショットや画面の文字をネットワークに送信しません。",
      network:
        "FlashTransAI がネットワークを使うのは、AI モデルのダウンロード（チェックサム検証付き）と、デジタル署名付きアップデートの確認だけです。",
      minimum: "FlashTransAI の最小要件：CPU は{cpu}、RAM {ram} GB、空き容量 {disk} GB、GPU 不要。",
      recommended: "FlashTransAI の推奨環境：4B 翻訳モデル用に RAM {ram} GB と SSD の空き容量 {disk} GB。",
      ocrModels: "FlashTransAI の文字認識（OCR）エンジン：{list}。",
      translationModels: "FlashTransAI の翻訳モデルは llama.cpp により CPU で動作します：{list}。",
      version: "FlashTransAI の最新バージョンは {version}（{date} リリース）です。",
      developer:
        "FlashTransAI は個人開発者が開発しているオープンソースソフトウェアです（GPL-3.0 ライセンス）。",
      updated: "この FlashTransAI のファクトの最終更新日は {date} です。",
    },
  },

  about: {
    /** Date the page text was last reviewed (sitemap lastmod). */
    updated: "2026-12-11",
    lead: "FlashTransAI を作った理由、大切にしている原則、連絡方法です。",
    who: "FlashTransAI は、個人開発者が作り、保守している個人プロジェクトです。",
    whoTitle: "作っている人",
    why: {
      title: "FlashTransAI を作った理由",
      text: "ベトナムの IT エンジニアの多くは、仕様書、設計書、システム画面など、日本語や英語の資料を毎日読みます。ところが文字は画像や PDF、コピーできないソフトの中にあることが少なくありません。FlashTransAI は、そうした画面上の文字をその場で読み取って翻訳するために作られました。",
    },
    principles: {
      title: "原則",
      offline: {
        title: "オフラインで動作",
        text: "既定で、文字の読み取りと翻訳はお使いのパソコン上で動作します。初回はモデルのダウンロードにネットワークが必要です。",
      },
      cpu: {
        title: "CPU で動作",
        text: "GPU は不要です。RAM {ram} GB のパソコンでも使えます。",
      },
      privacy: {
        title: "画面の内容は端末の中にとどまります",
        text: "既定で、スクリーンショット、画面上の文字、翻訳結果はパソコンの外に出ません。アプリがネットワークを使う場面と送る内容は{privacy}に記載しています。",
        link: "プライバシーポリシー",
      },
    },
    openSource: {
      title: "オープンソース",
      text: "FlashTransAI は GPL-3.0 ライセンスのオープンソースソフトウェアです。ソースコードは{repo}、ライセンス全文は{license}で読めます。",
      repo: "GitHub リポジトリ",
      license: "GNU GPL-3.0 のページ",
    },
    contact: {
      title: "連絡先",
      text: "ご意見、不具合の報告、ご質問は{issues}からお寄せください。",
      issues: "GitHub の issue",
    },
  },

  licensesPage: {
    lead: "FlashTransAI は第三者のデータ、ライブラリ、AI モデルを利用しています。各ソースはそれぞれのライセンスに従い、FlashTransAI はそれらのデータの著作権を主張しません。",
    dataTitle: "日本語辞書データ",
    dataNote:
      "辞書機能（近日公開）で使用します。データパックはライブラリからダウンロードする別ファイルで、CC BY-SA 4.0 で提供されます。データは FlashTransAI が変換・追加しています。",
    modelsTitle: "AI モデル",
    modelsNote:
      "モデルはライブラリで選んだときにパソコンへダウンロードされ、それぞれ作者のライセンスに従います。",
    head: ["ソース", "用途", "ライセンス", "作者 / 出典"],
    excludedTitle: "使用しないデータ",
    excluded:
      "KANJIDIC2 の SKIP コードと個人提供のフィールド、JMdict の英語以外の訳語、Unihan の第三者フィールド、Tatoeba の音声はデータパックに含めていません。",
  },
};

export const UI_STRINGS: Record<Lang, UI> = { vi, en, ja };
export const ui = (lang: Lang): UI => UI_STRINGS[lang];

/** "{name}" placeholders → values. */
export function fill(template: string, values: Record<string, string | number>): string {
  return template.replace(/\{(\w+)\}/g, (_, k: string) => (k in values ? String(values[k]) : `{${k}}`));
}

/** ISO date → localized date (UTC, so builds are reproducible). */
export function formatDate(iso: string, lang: Lang): string {
  const d = new Date(`${iso}T00:00:00Z`);
  const locale = { vi: "vi-VN", en: "en-US", ja: "ja-JP" }[lang];
  return new Intl.DateTimeFormat(locale, {
    year: "numeric",
    month: "long",
    day: "numeric",
    timeZone: "UTC",
  }).format(d);
}
