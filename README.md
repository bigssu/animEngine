# motion-tool

화면 없이 명령어로 쓰는 3D 동작 제작 도구입니다. GLB/FBX 캐릭터에 게임용 동작을 넣어 GLB로 저장합니다. 동작은 기본 제공 동작, 다른 파일의 동작, 여러 방향에서 찍은 영상 중에서 고를 수 있습니다. 그래픽카드는 쓰지 않습니다.

## 빠른 시작 (Windows)

```
motion-tool.exe demo test
motion-tool.exe run test\job_sword.json
```

내 캐릭터를 쓸 때는 먼저 뼈가 제대로 짝지어지는지 확인합니다.

```
motion-tool.exe inspect hero.fbx
```

그다음 작업 파일을 만들어 실행합니다. 파일 경로는 작업 파일이 있는 폴더를 기준으로 합니다.

```json
{
  "model": "hero.fbx",
  "out": "out/hero",
  "weapon": "sword",
  "motions": ["all"],
  "params": { "walk": { "time": 0.9, "amount": 1.1 } },
  "clips": [{ "file": "dance.fbx", "name": "dance", "loop": true }]
}
```

## 작업 파일 항목

| 항목 | 뜻 |
|---|---|
| `model` | GLB 또는 FBX. 뼈가 없으면 자동으로 만듭니다(손가락뼈 제외). 이때 `out`에 `모델_rigged.glb`도 남습니다 |
| `out` | 결과 폴더 |
| `name` | 결과 파일 이름. 생략하면 모델 이름. 폴더 구분자(`/`, `\`)는 쓸 수 없습니다 |
| `type` | `auto`(기본), `biped`, `quadruped` |
| `weapon` | `none`(기본), `sword`, `rifle` |
| `weapon_file` | 내 무기 파일. 손잡이가 원점, 칼날은 +Y, 총구는 +Z 방향이어야 합니다 |
| `motions` | `idle` `walk` `run` `attack` `hit` `death` `dodge_roll` `dodge_left` `dodge_right` `jump_start` `jump_loop` `jump_land` 또는 `all` |
| `params` | 동작별 조절. `time`은 길이 배율, `amount`는 보폭·이동 거리 등의 크기 배율(효과가 없는 동작도 있음) |
| `clips` | 다른 GLB/FBX의 동작 옮기기. `file`, `clip`(파일 안의 동작 이름), `name`, `loop`, `in_place`(제자리로 바꾸기), `bone_map` |
| `bone_map` | 자동으로 못 찾은 뼈를 직접 지정. 예: `{"thigh_l": "모델의 뼈 이름"}` |
| `rename_bones` | 뼈 이름을 언리얼 마네킹 이름으로 바꾸기. 기본 `true` |
| `keep_clips` | 모델에 원래 있던 동작 남기기. 기본 `true`. 이름이 겹치면 원래 동작 쪽에 `_original`을 붙입니다 |
| `videos` | 영상에서 동작 뽑기(아래 참고) |
| `edits` | 동작 고치기(아래 참고) |
| `sheets` | 확인용 이미지 저장. 기본 `true` |
| `shadows` | 캐릭터를 검은 윤곽으로만 그린 투명 이미지 `sheets/동작_shadow.png` 저장. 기본 `false` |
| `render`, `render_size` | 동작마다 조명과 그림자가 있는 영상을 `renders/`에 저장. 기본 `false`, 크기 640. ffmpeg가 PATH에 있어야 합니다 |
| `physics_check` | 동작의 물리적인 어색함을 재어 `report.json`의 `physics`에 참고 수치로 저장. 기본 `false`. 게임용 공격·회피는 일부러 빠르게 만들기 때문에 `jitter_m_s2`(급격한 속도 변화)가 `fail`로 나와도 정상일 수 있습니다 |
| `ffmpeg` | 입력 영상을 읽을 ffmpeg 위치. PATH에 있으면 생략 |
| `fps` | 초당 프레임 수. 기본 30 |

4족 캐릭터의 `dodge_roll`은 구르기 대신 뒤로 뛰기입니다.

## 영상에서 동작 뽑기

같은 동작을 여러 방향에서 찍은 영상의 윤곽에 캐릭터를 맞춥니다. 영상 파일을 읽으려면 [ffmpeg](https://ffmpeg.org)가 필요하고, PNG를 순서대로 넣은 폴더는 ffmpeg 없이 읽습니다.

```json
{
  "model": "hero.glb",
  "out": "out/hero",
  "videos": [{
    "name": "slash",
    "views": [
      { "file": "front.mp4", "yaw": 0 },
      { "file": "side.mp4", "yaw": 90 },
      { "file": "half.mp4", "yaw": 45 }
    ]
  }]
}
```

`demo`가 만드는 `job_video.json`으로 바로 해 볼 수 있습니다.

- `yaw`: 카메라 방향(도). 0은 정면, 90은 캐릭터의 왼쪽에서 본 모습
- `pitch`: 내려다보는 각도. `distance`: 카메라까지의 거리
- `delay_frames`: 카메라 사이의 시간 차이. 생략하면 자동으로 찾습니다. `videos`의 `max_delay`(초)가 찾는 범위입니다
- `background`: `auto`(기본), `alpha`, `mask`(흑백 윤곽 영상), `plain`(초록 천이나 벽처럼 한 색에 가까운 배경), `static`(고정된 배경)
- `remove_shadow`: `true`면 바닥 그림자를 몸에서 뺍니다. 몸과 배경의 색이 비슷하면 몸까지 지워질 수 있어 기본은 꺼져 있습니다
- `crop`, `trim`, `threshold`, `src_fps`: 영상의 일부만 쓰거나 배경 구분을 조절
- 한 번에 1,800프레임(초당 30프레임이면 60초)까지 읽습니다. 더 길면 `trim`으로 구간을 나눠 주세요
- `references`: 비슷한 동작이 든 GLB/FBX 목록 `[{ "file": "slash.fbx" }]`. 있으면 자세를 더 잘 찾습니다
- `videos`의 `loop`, `in_place`: 반복 동작, 제자리 동작. 무기 없이 찍었으면 `"weapon_in_video": false`

카메라가 세 대 이상이면 나머지와 맞지 않는 카메라를 자동으로 제외합니다. `report.json`에 카메라별 일치도, 찾은 시간 차이, 제외 여부가 남고 `sheets`에 비교 이미지가 저장됩니다.

잘 되는 조건: 카메라 고정, 배경이 단순함, 카메라 2~3대(정면·옆·비스듬히), 캐릭터와 체형이 비슷한 배우. 한 대로 찍으면 깊이를 알 수 없어 팔다리 각도가 크게 틀립니다. 체형이 많이 다르면 정확도가 떨어집니다.

## 동작 고치기

기본 동작, 옮겨온 동작, 영상에서 뽑은 동작에 모두 쓸 수 있습니다. 시간은 초입니다.

```json
"edits": {
  "attack": {
    "trim": [0.1, 0.9],
    "speed": 1.2,
    "rotate": [{ "bone": "spine", "deg": [10, 0, 0], "from": 0.2, "to": 0.5, "blend": 0.1 }],
    "move": [{ "bone": "hand_l", "cm": [0, 5, 0] }]
  }
}
```

- `trim` 구간 자르기, `speed` 빠르기, `mirror` 좌우 뒤집기, `smooth` 떨림 줄이기(0~20)
- `rotate`, `move`: 뼈를 돌리거나 옮기기. X는 캐릭터의 왼쪽, Y는 위, Z는 앞입니다. `move`는 골반·손·발에만 쓸 수 있습니다
- `lock_feet` 디딘 발 고정, `close_loop` 끝을 처음과 잇기
- `grip` 왼손으로 무기를 함께 잡기. 총에 옮겨온 동작은 자동으로 켜집니다. 맨손 달리기처럼 팔을 크게 흔드는 동작은 왼손이 총에 닿지 않는 순간이 있어 그때는 손을 놓습니다

## 결과

- `이름.glb`: 캐릭터와 모든 동작
- `weapon.glb`: 무기. 캐릭터의 `weapon_r` 뼈에 붙입니다
- `sheets/`: 동작별 확인 이미지. 재질과 그림자가 보이며 윗줄은 비스듬히 내려다본 모습, 아랫줄은 옆모습
- `report.json`: 검사 수치와 경고. `speed_cm_s`는 걷기·달리기에서 발이 미끄러지지 않는 이동 속도입니다

검사는 경고만 하며, 가져온 동작을 고치지 않습니다. 가져온 동작의 발 미끄러짐은 원본보다 심해졌을 때만 경고하고, 원본 수치는 `source_foot_slide_cm_s`에 남깁니다.

결과가 모델이나 다른 입력 파일을 덮어쓰게 되면 아무것도 저장하지 않고 멈춥니다.

## 언리얼에서 쓰기

1. 콘텐츠 브라우저에 `이름.glb`를 끌어다 놓고 스켈레탈 메시와 애니메이션을 함께 가져옵니다.
2. `attack`, `dodge_*` 중 `report.json`에서 `root_motion`이 `true`인 동작은 애니메이션 시퀀스에서 Enable Root Motion을 켭니다.
3. `walk`, `run`은 캐릭터 이동 속도를 `speed_cm_s` 값에 맞춥니다.
4. 점프 높이는 캐릭터 무브먼트가 처리하고, 동작은 시작·공중·착지로 나뉩니다.
5. `weapon.glb`를 가져와 `weapon_r` 뼈에 붙입니다.

뼈 이름은 마네킹과 같게 바꾸지만 비율과 뼈 축은 원래 모델을 따릅니다. 마네킹용 애니메이션과 함께 쓰려면 IK 리타게터를 거치세요.

## 지원하지 않는 것

Draco·Meshopt로 압축된 GLB, 여러 파일로 나뉜 glTF, FBX 저장.

## 빌드

Rust와 C 컴파일러가 필요합니다. `cargo build --release`, 테스트는 `cargo test`(1분 남짓).

`motion-tool bench`는 정답을 아는 가상 영상으로 윤곽 일치도와 관절 각도 오차를 잽니다. 몇 분 걸립니다.

## 라이선스

`formframe/`은 [FormFrame](https://github.com/sungkue/FormFrame) 엔진(커밋 `2daca75`)을 옮겨 온 것이고, `sheet`에 자세 수를 정하는 `poses` 항목 하나를 더했습니다. FormFrame은 AGPL-3.0-or-later 또는 상용 라이선스입니다.

이 엔진이 프로그램에 합쳐져 있으므로 혼자 쓰는 데는 제한이 없지만, **이 프로그램을 다른 사람에게 배포하거나 온라인 서비스로 제공하면 전체 소스를 AGPL로 공개해야 합니다.** 이 도구로 만든 GLB, 이미지, 영상에는 적용되지 않습니다. 자세한 내용은 `formframe/LICENSE-COMMERCIAL.md`에 있습니다.
