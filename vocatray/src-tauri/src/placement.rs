//! 카드 창을 트레이 아이콘 옆에 놓는 위치 계산 (모두 물리 픽셀).

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Area {
    /// 점이 영역 안에 있는가 (오른쪽·아래 끝은 바깥)
    pub fn contains(&self, x: f64, y: f64) -> bool {
        (self.x..self.x + self.w).contains(&x) && (self.y..self.y + self.h).contains(&y)
    }
}

/// 아이콘 위에 자리가 있으면 위(Windows 작업 표시줄), 없으면 아래(macOS 메뉴 막대)에 놓고,
/// 화면 가장자리를 넘지 않게 작업 영역(`work`, 작업 표시줄 제외) 안으로 밀어 넣는다.
pub fn place_card(icon: Area, card_w: f64, card_h: f64, work: Area, gap: f64) -> (f64, f64) {
    let centered = icon.x + icon.w / 2.0 - card_w / 2.0;
    let x = clamp(centered, work.x + gap, work.x + work.w - card_w - gap);
    let above = icon.y - gap - card_h;
    let y = if above >= work.y { above } else { icon.y + icon.h + gap };
    let y = clamp(y, work.y, work.y + work.h - card_h);
    (x, y)
}

/// 바탕화면 창 — 왼쪽 아래 모서리(`anchor`)에서 위로 `h`만큼 놓는다. 펼치고 접어도 바닥선이 그대로다.
/// 작업 영역을 넘으면 안으로 민다 (위로 넘치면 내려 그린다).
pub fn place_desk(anchor: (f64, f64), w: f64, h: f64, work: Area) -> (f64, f64) {
    let x = clamp(anchor.0, work.x, work.x + work.w - w);
    let y = clamp(anchor.1 - h, work.y, work.y + work.h - h);
    (x, y)
}

/// 바탕화면 창의 처음 자리 — 작업 영역 오른쪽 아래에서 `gap`만큼 안쪽 (`w`는 창 폭)
pub fn default_desk_anchor(work: Area, w: f64, gap: f64) -> (f64, f64) {
    (work.x + work.w - w - gap, work.y + work.h - gap)
}

/// 놓은 자리(왼쪽 아래 모서리)를 작업 영역 안으로 당긴다 — 작업 표시줄 위나 화면 밖으로 조금 넘겨 놓아도
/// 그 근처에 붙게 (`w`, `h`는 창 크기). 안쪽이면 그대로.
pub fn clamp_desk_anchor(anchor: (f64, f64), w: f64, h: f64, work: Area) -> (f64, f64) {
    let (x, y) = place_desk(anchor, w, h, work);
    (x, y + h)
}

/// 점을 담은 첫 영역의 번호 — 저장된 자리가 아직 어느 화면 안에 있는지 (모니터를 뺐을 수 있다)
pub fn area_index(areas: &[Area], x: f64, y: f64) -> Option<usize> {
    areas.iter().position(|a| a.contains(x, y))
}

/// 카드가 작업 영역보다 커서 min > max가 돼도 패닉하지 않는 clamp (min 우선).
fn clamp(v: f64, min: f64, max: f64) -> f64 {
    v.min(max).max(min)
}

#[cfg(test)]
mod tests {
    use super::*;

    // 1920x1080 화면, 아래쪽 48px 작업 표시줄
    const WORK: Area = Area { x: 0.0, y: 0.0, w: 1920.0, h: 1032.0 };

    #[test]
    fn contains_excludes_right_and_bottom_edges() {
        let icon = Area { x: 10.0, y: 20.0, w: 30.0, h: 30.0 };
        assert!(icon.contains(10.0, 20.0));
        assert!(icon.contains(39.5, 49.5));
        assert!(!icon.contains(40.0, 30.0));
        assert!(!icon.contains(20.0, 50.0));
        assert!(!icon.contains(9.5, 30.0));
    }

    #[test]
    fn bottom_taskbar_puts_card_above_icon() {
        let icon = Area { x: 1500.0, y: 1040.0, w: 32.0, h: 32.0 };
        let (x, y) = place_card(icon, 340.0, 200.0, WORK, 8.0);
        assert_eq!(x, 1516.0 - 170.0);
        assert_eq!(y, 1040.0 - 8.0 - 200.0);
    }

    #[test]
    fn icon_near_right_edge_keeps_card_on_screen() {
        let icon = Area { x: 1880.0, y: 1040.0, w: 32.0, h: 32.0 };
        let (x, _) = place_card(icon, 340.0, 200.0, WORK, 8.0);
        assert_eq!(x, 1920.0 - 340.0 - 8.0);
    }

    #[test]
    fn top_menu_bar_puts_card_below_icon() {
        // macOS: 메뉴 막대(0~25px)는 작업 영역 밖
        let work = Area { x: 0.0, y: 25.0, w: 1440.0, h: 875.0 };
        let icon = Area { x: 1200.0, y: 0.0, w: 24.0, h: 24.0 };
        let (_, y) = place_card(icon, 340.0, 200.0, work, 8.0);
        assert_eq!(y, 24.0 + 8.0);
    }

    #[test]
    fn desk_grows_upward_from_its_bottom_left_corner() {
        assert_eq!(place_desk((1600.0, 1000.0), 240.0, 100.0, WORK), (1600.0, 900.0));
        assert_eq!(place_desk((1600.0, 1000.0), 240.0, 300.0, WORK), (1600.0, 700.0), "바닥선은 그대로");
    }

    #[test]
    fn desk_is_pushed_inside_the_work_area() {
        assert_eq!(place_desk((100.0, 150.0), 240.0, 300.0, WORK), (100.0, 0.0), "위로 넘치면 내려 그린다");
        assert_eq!(place_desk((1800.0, 1000.0), 240.0, 100.0, WORK).0, 1920.0 - 240.0, "오른쪽으로 넘치면 왼쪽으로");
    }

    #[test]
    fn default_desk_anchor_is_bottom_right_with_gap() {
        assert_eq!(default_desk_anchor(WORK, 240.0, 6.0), (1920.0 - 240.0 - 6.0, 1032.0 - 6.0));
    }

    #[test]
    fn area_index_finds_monitor_or_none_when_unplugged() {
        let second = Area { x: 1920.0, y: 0.0, w: 1280.0, h: 1024.0 };
        assert_eq!(area_index(&[WORK, second], 2000.0, 500.0), Some(1));
        assert_eq!(area_index(&[WORK], 2000.0, 500.0), None, "모니터를 빼서 어느 화면에도 없다");
    }

    #[test]
    fn dropped_desk_anchor_is_pulled_back_into_the_work_area() {
        assert_eq!(clamp_desk_anchor((500.0, 1042.0), 100.0, 30.0, WORK), (500.0, 1032.0), "작업 표시줄 위로 10px 내려놓았다");
        assert_eq!(clamp_desk_anchor((-20.0, 600.0), 100.0, 30.0, WORK), (0.0, 600.0), "왼쪽 끝을 20px 넘겼다");
        assert_eq!(clamp_desk_anchor((500.0, 600.0), 100.0, 30.0, WORK), (500.0, 600.0), "안쪽이면 그대로");
    }

    #[test]
    fn card_bigger_than_work_area_does_not_panic() {
        let tiny = Area { x: 0.0, y: 0.0, w: 100.0, h: 100.0 };
        let icon = Area { x: 50.0, y: 90.0, w: 10.0, h: 10.0 };
        let (x, y) = place_card(icon, 340.0, 200.0, tiny, 8.0);
        assert!(x.is_finite() && y.is_finite());
    }
}
